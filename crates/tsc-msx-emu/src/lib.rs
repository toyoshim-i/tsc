//! MSX TSC-16 Cartridge Emulator with C ABI for `blueMSX-libretro`.
//!
//! Emulates the full RP2350B MSX cartridge specification (`docs/msx-cartridge-spec.md`
//! and `docs/chip-spec.md`):
//! - Upward-compatible ASCII8 mapper (`$4000..=$BFFF`, 4 x 8 KiB pages)
//! - `$5FFF` Extended I/O unlock (`$55` -> `$AA` unlocks, `$00` relocks)
//! - `$5000..=$50FF` System Block (15-bit bank switching up to 256 MiB Flash)
//! - `$5100..=$52FF` Sound Block (`XFER` targets 0..=4 including `.tscbnk` bulk load,
//!   Format 0 SMF sequencer with Falcom A/B loops, MIDI router with 2-op FM pairing,
//!   bit-exact `tsc_synth::SoundChip`, and separated synth/sequencer telemetry)

use std::slice;
use tsc_synth::{
    BLOCK_SIZE, DataTarget, PATCH_TABLE_SIZE, PCM_SIZE, SAMPLE_RATE,
    SAMPLE_TABLE_SIZE, SEQ_SIZE, SoundChip, reg,
};

// ---------------------------------------------------------------------------
// MIDI Router (matches aun/synth/midi.aun)
// ---------------------------------------------------------------------------
struct MidiRouter {
    header: [u8; 64],
    meta: [u8; 1024],
    bank_loaded: bool,
    owner: [u8; 16],
    note: [u8; 16],
    velocity: [u8; 16],
    age: [u32; 16],
    serial: u32,
    sequenced: [bool; 16],
    from_smf: bool,
    seq_gain: u32,
    is_mod: [bool; 16],
    program: [u8; 16],
    vol: [u8; 16],
    expr: [u8; 16],
    pan: [u8; 16],
    cut: [u8; 16],
    mod_cc: [u8; 16],
    rate: [u8; 16],
    send: [u8; 16],
    rpn_msb: [u8; 16],
    rpn_lsb: [u8; 16],
    semis: [u8; 16],
    cents: [u8; 16],
    wheel: [i32; 16],
}

impl MidiRouter {
    fn new() -> Self {
        let mut s = Self {
            header: [0; 64],
            meta: [0; 1024],
            bank_loaded: false,
            owner: [255; 16],
            note: [255; 16],
            velocity: [0; 16],
            age: [0; 16],
            serial: 0,
            sequenced: [false; 16],
            from_smf: false,
            seq_gain: 127,
            is_mod: [false; 16],
            program: [0; 16],
            vol: [127; 16],
            expr: [127; 16],
            pan: [0; 16],
            cut: [0; 16],
            mod_cc: [0; 16],
            rate: [0; 16],
            send: [127; 16],
            rpn_msb: [127; 16],
            rpn_lsb: [127; 16],
            semis: [2; 16],
            cents: [0; 16],
            wheel: [0; 16],
        };
        s.reset();
        s
    }

    fn reset(&mut self) {
        self.bank_loaded = false;
        self.serial = 0;
        self.seq_gain = 127;
        for c in 0..16usize {
            self.owner[c] = if c < 8 { c as u8 } else { 15 };
            self.note[c] = 255;
            self.velocity[c] = 0;
            self.age[c] = 0;
            self.sequenced[c] = false;
            self.is_mod[c] = false;
            self.program[c] = 0;
            self.vol[c] = 127;
            self.expr[c] = 127;
            self.pan[c] = 0;
            self.cut[c] = 0;
            self.mod_cc[c] = 0;
            self.rate[c] = 0;
            self.send[c] = 127;
            self.rpn_msb[c] = 127;
            self.rpn_lsb[c] = 127;
            self.semis[c] = 2;
            self.cents[c] = 0;
            self.wheel[c] = 0;
        }
    }

    fn release(&mut self, chip: &mut SoundChip, v: usize) {
        if self.note[v] != 255 {
            chip.write_reg(reg::voice_reg(v, reg::voice::KEY), 0);
        }
        self.note[v] = 255;
        self.sequenced[v] = false;
    }

    fn apply_bank(&mut self, chip: &mut SoundChip) {
        let mut total: u32 = 0;
        for c in 0..16usize {
            self.release(chip, c);
            self.is_mod[c] = false;
            self.program[c] = 0;
            self.vol[c] = 127;
            self.expr[c] = 127;
            self.pan[c] = 0;
            self.cut[c] = 0;
            self.mod_cc[c] = 0;
            self.rate[c] = 0;
            self.send[c] = 127;
            self.wheel[c] = 0;
            self.semis[c] = 2;
            self.cents[c] = 0;
            total += self.header[16 + c] as u32;
        }
        if total > 0 && total <= 16 {
            let mut v = 0usize;
            for c in 0..16usize {
                let n = self.header[16 + c] as usize;
                for _ in 0..n {
                    self.owner[v] = c as u8;
                    v += 1;
                }
            }
            while v < 16 {
                self.owner[v] = 255;
                v += 1;
            }
        }
        for i in 0..4usize {
            chip.write_reg(0x041 + i as u16, self.header[12 + i]);
        }
    }

    fn bend(&self, c: usize) -> u16 {
        let range = (self.semis[c] as i32) * 256 + ((self.cents[c] as i32) * 256 + 50) / 100;
        let scaled = self.wheel[c] * range;
        let bias = if scaled < 0 { -4096 } else { 4096 };
        ((scaled + bias) / 8192) as u16
    }

    fn scaled_velocity(&self, c: usize, v: usize) -> u8 {
        let level = (self.velocity[v] as u32) * (self.vol[c] as u32) * (self.expr[c] as u32);
        let val = level / 16129;
        if self.sequenced[v] {
            ((val * self.seq_gain) / 127) as u8
        } else {
            val as u8
        }
    }

    fn performance(&self, chip: &mut SoundChip, c: usize, v: usize, cc: u8) {
        let b = 0x100u16 + ((v as u16) << 4);
        if self.is_mod[v] {
            if cc == 255 || cc == 6 || cc == 38 {
                let u = self.bend(c);
                chip.write_reg(b + 8, u as u8);
                chip.write_reg(b + 9, (u >> 8) as u8);
            }
            return;
        }
        if cc == 255 || cc == 7 || cc == 11 {
            chip.write_reg(b + 4, self.scaled_velocity(c, v));
        }
        if cc == 255 || cc == 10 {
            chip.write_reg(b + 5, self.pan[c]);
        }
        if cc == 255 || cc == 74 {
            chip.write_reg(b + 6, self.cut[c]);
        }
        if cc == 255 || cc == 91 {
            chip.write_reg(b + 7, self.send[c]);
        }
        if cc == 255 || cc == 6 || cc == 38 {
            let u = self.bend(c);
            chip.write_reg(b + 8, u as u8);
            chip.write_reg(b + 9, (u >> 8) as u8);
        }
        if cc == 255 || cc == 1 {
            chip.write_reg(b + 10, self.mod_cc[c]);
        }
        if cc == 255 || cc == 76 {
            chip.write_reg(b + 11, self.rate[c]);
        }
    }

    fn note_on(&mut self, chip: &mut SoundChip, c: usize, key: u8, vel: u8) {
        let prog = self.program[c] as usize;
        let meta = prog << 4;
        let pair = self.bank_loaded && self.meta[meta + 12] == 1;
        let mut best: Option<usize> = None;
        let mut oldest: u32 = 0;
        let mut i = 0usize;
        while i < 16 {
            let v = i;
            i += 1;
            if self.owner[v] == c as u8 {
                if pair {
                    if i >= 16 || self.owner[i] != c as u8 {
                        break;
                    }
                    i += 1;
                }
                if self.note[v] == 255 {
                    best = Some(v);
                    break;
                }
                let age = self.serial.wrapping_sub(self.age[v]);
                if best.is_none() || age > oldest {
                    best = Some(v);
                    oldest = age;
                }
            }
        }
        let mut v = match best {
            Some(v) => v,
            None => return,
        };
        self.serial = self.serial.wrapping_add(1);
        let u = self.bend(c);
        if pair {
            let ratio_hi = (self.meta[meta + 13] as i8) as i32;
            let ratio_lo = (chip.patch_table()[(prog << 6) + 57] as i8) as i32;
            let pitch_q8 = (((key as i32) << 8) + (ratio_hi << 8) + ratio_lo).clamp(0, 32767);
            self.sequenced[v] = self.from_smf;
            self.is_mod[v] = true;
            self.age[v] = self.serial;
            self.note[v] = key;
            let mb = 0x100u16 + ((v as u16) << 4);
            chip.write_reg(mb + 1, self.meta[meta + 14] & 63);
            chip.write_reg(mb + 2, (pitch_q8 & 255) as u8);
            chip.write_reg(mb + 3, (pitch_q8 >> 8) as u8);
            chip.write_reg(mb + 4, 127);
            chip.write_reg(mb + 5, 0);
            chip.write_reg(mb + 6, 0);
            chip.write_reg(mb + 7, 0);
            chip.write_reg(mb + 8, u as u8);
            chip.write_reg(mb + 9, (u >> 8) as u8);
            chip.write_reg(mb + 10, 0);
            chip.write_reg(mb + 11, 0);
            chip.write_reg(mb + 12, 0);
            v += 1;
        }
        self.sequenced[v] = self.from_smf;
        self.is_mod[v] = false;
        self.age[v] = self.serial;
        self.note[v] = key;
        self.velocity[v] = vel;
        let cb = 0x100u16 + ((v as u16) << 4);
        chip.write_reg(cb + 1, prog as u8);
        chip.write_reg(cb + 2, 0);
        chip.write_reg(cb + 3, key);
        chip.write_reg(cb + 4, self.scaled_velocity(c, v));
        chip.write_reg(cb + 5, self.pan[c]);
        chip.write_reg(cb + 6, self.cut[c]);
        chip.write_reg(cb + 7, self.send[c]);
        chip.write_reg(cb + 8, u as u8);
        chip.write_reg(cb + 9, (u >> 8) as u8);
        chip.write_reg(cb + 10, self.mod_cc[c]);
        chip.write_reg(cb + 11, self.rate[c]);
        chip.write_reg(cb + 12, if pair { 1 } else { 0 });
        chip.write_reg(cb, 0x80);
    }

    fn control(&mut self, chip: &mut SoundChip, c: usize, cc: u8, value: u8) {
        match cc {
            1 => self.mod_cc[c] = value,
            7 => self.vol[c] = value,
            10 => self.pan[c] = value.wrapping_sub(64),
            11 => self.expr[c] = value,
            74 => self.cut[c] = value.wrapping_sub(64),
            76 => self.rate[c] = value.wrapping_sub(64),
            91 => self.send[c] = value,
            101 => {
                self.rpn_msb[c] = value;
                return;
            }
            100 => {
                self.rpn_lsb[c] = value;
                return;
            }
            98 | 99 => {
                self.rpn_msb[c] = 127;
                self.rpn_lsb[c] = 127;
                return;
            }
            6 | 38 => {
                if self.rpn_msb[c] != 0 || self.rpn_lsb[c] != 0 {
                    return;
                }
                if cc == 6 {
                    self.semis[c] = value;
                } else {
                    self.cents[c] = value.min(99);
                }
            }
            120 | 123 => {}
            _ => return,
        }
        for v in 0..16usize {
            if self.owner[v] == c as u8 && self.note[v] != 255 {
                if cc == 120 || cc == 123 {
                    self.release(chip, v);
                } else {
                    self.performance(chip, c, v, cc);
                }
            }
        }
    }

    fn cost(cin: u8, d2: u8) -> u32 {
        if cin == 11 || cin == 14 || (cin == 9 && d2 != 0) {
            9
        } else {
            1
        }
    }

    fn smf_event(&mut self, chip: &mut SoundChip, status: u8, a: u8, b: u8) -> u32 {
        self.from_smf = true;
        let cin = status >> 4;
        let c = (status & 15) as usize;
        if a < 128 && b < 128 {
            if cin == 8 || (cin == 9 && b == 0) {
                for v in 0..16usize {
                    if self.owner[v] == c as u8 && self.note[v] == a {
                        self.release(chip, v);
                    }
                }
            } else if cin == 9 {
                self.note_on(chip, c, a, b);
            } else if cin == 11 {
                self.control(chip, c, a, b);
            } else if cin == 12 {
                if self.bank_loaded {
                    for v in 0..16usize {
                        if self.owner[v] == c as u8 {
                            self.release(chip, v);
                        }
                    }
                }
                self.program[c] = a.min(63);
            } else if cin == 14 {
                self.wheel[c] = ((a as i32) | ((b as i32) << 7)) - 8192;
                for v in 0..16usize {
                    if self.owner[v] == c as u8 && self.note[v] != 255 {
                        self.performance(chip, c, v, 6);
                    }
                }
            }
        }
        self.from_smf = false;
        Self::cost(cin, b)
    }

    fn smf_gain(&mut self, chip: &mut SoundChip, gain: u32) {
        self.seq_gain = gain;
        for v in 0..16usize {
            if self.sequenced[v] && !self.is_mod[v] {
                let c = self.owner[v] as usize;
                if c < 16 {
                    self.performance(chip, c, v, 7);
                }
            }
        }
    }

    fn smf_stop(&mut self, chip: &mut SoundChip) {
        for v in 0..16usize {
            if self.sequenced[v] {
                self.release(chip, v);
            }
        }
        self.seq_gain = 127;
    }
}

// ---------------------------------------------------------------------------
// Format 0 SMF Sequencer (matches aun/rp2350/seq.aun)
// ---------------------------------------------------------------------------
const NONE: u32 = 0xFFFF_FFFF;

struct SmfSequencer {
    status: u8, // 0=idle/paused, 2=playing/fading, 128=error
    source: u32,
    flash: bool,
    paused: bool,
    header_pending: bool,
    pos: u32,
    end: u32,
    run: u8,
    step_per_block: u32,
    tempo: u32,
    clocked: bool,
    credit: u32,
    delta: u32,
    loop_pos: u32,
    loop_run: u8,
    loop_tempo: u32,
    elapsed_flag: bool,
    fade: u32,
    // Sequencer telemetry
    bpm: u16,
    loop_cnt: u8,
    elapsed_cs: u32,
    sub_blk: u8,
    // Latched register state
    reg_flags: u8,
    reg_addr_lo: [u8; 2],
    reg_addr: u32,
    pending_cmd: u8,
    pending_start: u32,
}

impl SmfSequencer {
    fn new() -> Self {
        Self {
            status: 0,
            source: 0,
            flash: false,
            paused: false,
            header_pending: false,
            pos: 0,
            end: 0,
            run: 0,
            step_per_block: 0,
            tempo: 1_500_000,
            clocked: false,
            credit: 0,
            delta: NONE,
            loop_pos: NONE,
            loop_run: 0,
            loop_tempo: 0,
            elapsed_flag: false,
            fade: 0,
            bpm: 0,
            loop_cnt: 0,
            elapsed_cs: 0,
            sub_blk: 0,
            reg_flags: 0,
            reg_addr_lo: [0; 2],
            reg_addr: 0,
            pending_cmd: 255,
            pending_start: 0,
        }
    }

    fn reset(&mut self) {
        *self = Self::new();
    }

    fn update_bpm(&mut self) {
        if self.tempo == 0 {
            self.bpm = 0;
        } else {
            self.bpm = ((180_000_000u32 + (self.tempo >> 1)) / self.tempo).clamp(1, 65535) as u16;
        }
    }

    fn stop(&mut self, status: u8, midi: &mut MidiRouter, chip: &mut SoundChip) {
        self.status = status;
        self.paused = false;
        self.fade = 0;
        self.bpm = 0;
        self.loop_cnt = 0;
        self.elapsed_cs = 0;
        self.sub_blk = 0;
        midi.smf_stop(chip);
    }

    fn write_reg(&mut self, off: u16, val: u8) {
        match off {
            reg::SEQ_CMD => {
                self.pending_cmd = val;
                if val == 1 {
                    self.pending_start =
                        (self.reg_addr & 0x00FF_FFFF) | (((self.reg_flags & 3) as u32) << 24);
                }
            }
            reg::SEQ_FLAGS => self.reg_flags = val,
            reg::SEQ_ADDR_0 => self.reg_addr_lo[0] = val,
            reg::SEQ_ADDR_1 => self.reg_addr_lo[1] = val,
            reg::SEQ_ADDR_2 => {
                self.reg_addr = (self.reg_addr_lo[0] as u32)
                    | ((self.reg_addr_lo[1] as u32) << 8)
                    | ((val as u32) << 16);
            }
            _ => {}
        }
    }

    /// Sequencer-only telemetry (`+$060..=+$07F`). Strictly all `0x00` when idle.
    fn read_telem(&self, off: u16, midi: &MidiRouter) -> u8 {
        if self.status != 2 && !self.paused {
            return 0;
        }
        match off {
            reg::SEQ_TYPE => 1, // SMF
            reg::SEQ_STATE => {
                if self.paused {
                    3
                } else if self.fade > 0 {
                    2
                } else {
                    1
                }
            }
            reg::SEQ_TEMPO_LO => (self.bpm & 0xFF) as u8,
            reg::SEQ_TEMPO_HI => (self.bpm >> 8) as u8,
            reg::SEQ_LOOP_CNT => self.loop_cnt,
            reg::SEQ_ELAPSED_0 => (self.elapsed_cs & 0xFF) as u8,
            reg::SEQ_ELAPSED_1 => ((self.elapsed_cs >> 8) & 0xFF) as u8,
            reg::SEQ_ELAPSED_2 => ((self.elapsed_cs >> 16) & 0xFF) as u8,
            0x070..=0x07F => {
                let ch = midi.owner[(off - 0x070) as usize];
                if ch < 16 { 0x80 | ch } else { 0 }
            }
            _ => 0,
        }
    }

    fn get_byte(&self, idx: u32, flash: &[u8], chip: &SoundChip) -> u8 {
        let i = idx as usize;
        if self.flash {
            flash.get(i).copied().unwrap_or(0)
        } else {
            chip.seq_data().get(i).copied().unwrap_or(0)
        }
    }

    fn read_be(&self, idx: u32, n: u32, flash: &[u8], chip: &SoundChip) -> u32 {
        let mut x = 0u32;
        for j in 0..n {
            x = (x << 8) | (self.get_byte(idx + j, flash, chip) as u32);
        }
        x
    }

    fn command(&mut self, cmd: u8, flash: &[u8], midi: &mut MidiRouter, chip: &mut SoundChip) {
        if cmd == 0 {
            self.stop(0, midi, chip);
            return;
        }
        if cmd == 3 && self.status == 2 {
            self.paused = true;
            self.status = 0;
            midi.smf_gain(chip, 0);
            return;
        }
        if cmd == 2 && self.status == 2 {
            self.fade = 1500;
            return;
        }
        if cmd != 1 {
            return;
        }
        if self.paused && (self.source ^ self.pending_start) & 0x01FF_FFFF == 0 {
            self.paused = false;
            self.status = 2;
            let g = if self.fade == 0 {
                127
            } else {
                self.fade * 127 / 1500
            };
            midi.smf_gain(chip, g);
            return;
        }
        self.stop(2, midi, chip);
        self.source = self.pending_start;
        self.flash = (self.source & 0x0100_0000) != 0;
        self.pos = self.source & 0x00FF_FFFF;
        self.end = if self.flash {
            flash.len().min(0x0100_0000) as u32
        } else {
            SEQ_SIZE as u32
        };
        if self.pos.saturating_add(22) > self.end {
            self.stop(128, midi, chip);
            return;
        }
        self.header_pending = true;
        self.tempo = 1_500_000;
        self.update_bpm();
        self.loop_cnt = 0;
        self.elapsed_cs = 0;
        self.sub_blk = 0;
        self.clocked = false;
        self.credit = 0;
        self.fade = 0;
        self.delta = NONE;
        self.run = 0;
        self.loop_pos = NONE;
        self.elapsed_flag = false;
    }

    fn parse_header(&mut self, flash: &[u8], chip: &SoundChip) -> bool {
        if self.read_be(self.pos, 4, flash, chip) != 0x4D54_6864
            || self.read_be(self.pos + 4, 4, flash, chip) != 6
            || self.read_be(self.pos + 8, 4, flash, chip) != 1
            || self.read_be(self.pos + 14, 4, flash, chip) != 0x4D54_726B
        {
            return false;
        }
        let ppqn = self.read_be(self.pos + 12, 2, flash, chip);
        let len = self.read_be(self.pos + 18, 4, flash, chip);
        self.pos += 22;
        if ppqn == 0 || ppqn >= 32768 || len > self.end - self.pos {
            return false;
        }
        self.end = self.pos + len;
        self.step_per_block = ppqn * 2000;
        self.header_pending = false;
        true
    }

    fn vlq(&mut self, flash: &[u8], chip: &SoundChip) -> u32 {
        let mut val = 0u32;
        for _ in 0..4 {
            if self.pos >= self.end {
                return NONE;
            }
            let b = self.get_byte(self.pos, flash, chip);
            self.pos += 1;
            val = (val << 7) | ((b & 127) as u32);
            if b < 128 {
                return val;
            }
        }
        NONE
    }

    fn parse_meta(
        &mut self,
        kind: u8,
        len: u32,
        flash: &[u8],
        midi: &mut MidiRouter,
        chip: &mut SoundChip,
    ) -> bool {
        if kind == 47 {
            self.stop(0, midi, chip);
            return len == 0;
        }
        if kind == 81 {
            if len != 3 {
                return false;
            }
            self.tempo = self.read_be(self.pos, 3, flash, chip).wrapping_mul(3);
            if self.tempo == 0 {
                return false;
            }
            self.update_bpm();
        }
        if kind == 6 && len == 1 {
            let mark = self.get_byte(self.pos, flash, chip);
            if mark == b'A' {
                self.loop_pos = self.pos + 1;
                self.loop_tempo = self.tempo;
                self.loop_run = self.run;
                self.elapsed_flag = false;
            } else if mark == b'B'
                && self.loop_pos != NONE
                && self.elapsed_flag
                && self.reg_flags & 2 != 0
            {
                self.pos = self.loop_pos;
                self.tempo = self.loop_tempo;
                self.update_bpm();
                self.loop_cnt = self.loop_cnt.wrapping_add(1);
                self.run = self.loop_run;
                return true;
            }
        }
        self.pos += len;
        true
    }

    fn parse_event(
        &mut self,
        flash: &[u8],
        midi: &mut MidiRouter,
        chip: &mut SoundChip,
    ) -> u32 {
        if self.pos >= self.end {
            return 0;
        }
        let b = self.get_byte(self.pos, flash, chip);
        if b >= 128 {
            self.pos += 1;
            if b >= 240 {
                let mut kind = 0u8;
                if b == 255 {
                    if self.pos >= self.end {
                        return 0;
                    }
                    kind = self.get_byte(self.pos, flash, chip);
                    self.pos += 1;
                } else if b != 240 && b != 247 {
                    return 0;
                }
                self.run = 0;
                let len = self.vlq(flash, chip);
                if len == NONE || len > self.end - self.pos {
                    return 0;
                }
                return if self.parse_meta(kind, len, flash, midi, chip) {
                    2
                } else {
                    0
                };
            }
            self.run = b;
        }
        if self.run < 128 || self.pos >= self.end {
            return 0;
        }
        let cin = self.run >> 4;
        let a = self.get_byte(self.pos, flash, chip);
        self.pos += 1;
        let mut d = 0u8;
        if cin != 12 && cin != 13 {
            if self.pos >= self.end {
                return 0;
            }
            d = self.get_byte(self.pos, flash, chip);
            self.pos += 1;
        }
        if a >= 128 || d >= 128 {
            return 0;
        }
        midi.smf_event(chip, self.run, a, d)
    }

    fn step(&mut self, flash: &[u8], midi: &mut MidiRouter, chip: &mut SoundChip) {
        if self.pending_cmd != 255 {
            let cmd = self.pending_cmd;
            self.pending_cmd = 255;
            self.command(cmd, flash, midi, chip);
        }
        if self.status != 2 {
            return;
        }
        self.sub_blk += 1;
        if self.sub_blk >= 15 {
            self.sub_blk = 0;
            self.elapsed_cs = (self.elapsed_cs + 1) & 0x00FF_FFFF;
        }
        if self.fade > 0 {
            self.fade -= 1;
            if self.fade == 0 {
                self.stop(0, midi, chip);
                return;
            }
            if self.fade % 12 == 0 {
                midi.smf_gain(chip, self.fade * 127 / 1500);
            }
        }
        if self.header_pending && !self.parse_header(flash, chip) {
            self.stop(128, midi, chip);
            return;
        }
        if self.clocked && self.credit < 0xF000_0000 {
            self.credit = self.credit.wrapping_add(self.step_per_block);
        }
        let mut budget = 80u32;
        while budget != 0 {
            if self.pos >= self.end {
                self.stop(128, midi, chip);
                return;
            }
            if self.delta == NONE {
                self.clocked = true;
                self.delta = self.vlq(flash, chip);
                if self.delta == NONE {
                    self.stop(128, midi, chip);
                    return;
                }
                if self.delta > 0 {
                    self.elapsed_flag = true;
                }
            }
            let ticks = self.credit / self.tempo;
            if ticks < self.delta {
                self.delta -= ticks;
                self.credit -= ticks * self.tempo;
                return;
            }
            self.credit -= self.delta * self.tempo;
            self.delta = NONE;
            let cost = self.parse_event(flash, midi, chip);
            if cost == 0 {
                self.stop(128, midi, chip);
                return;
            }
            if self.status != 2 {
                return;
            }
            if cost >= budget {
                return;
            }
            budget -= cost;
        }
    }
}

// ---------------------------------------------------------------------------
// Complete MSX Cartridge Emulator
// ---------------------------------------------------------------------------
pub struct TscMsxCart {
    flash: Vec<u8>,
    page_banks: [u16; 4], // MSX Pages 2..=5 ($4000, $6000, $8000, $A000)
    ext_io_unlocked: bool,
    unlock_armed: bool,

    // System Block ($5000..=$50FF)
    sys_status: u8,
    sys_errcode: u8,
    reg_bank_lo: u8,
    reg_bank_hi: u8,
    reg_bank_page: u8,

    // XFER ($5120..=$512A)
    xfer_regs: [u8; 16],
    xfer_ctrl: u8,
    xfer_err: bool,

    // Sound core, MIDI router, SMF sequencer
    chip: SoundChip,
    midi: MidiRouter,
    seq: SmfSequencer,

    // 48 kHz -> host sample rate resampler state
    blk_l: [i16; BLOCK_SIZE],
    blk_r: [i16; BLOCK_SIZE],
    blk_m: [i16; BLOCK_SIZE],
    blk_pos: usize,
    prev_l: i16,
    prev_r: i16,
    curr_l: i16,
    curr_r: i16,
    phase_fp: u32, // Q16.16 fractional position between prev and curr
}

impl TscMsxCart {
    pub fn new(flash_data: &[u8]) -> Self {
        let mut flash = flash_data.to_vec();
        // Ensure at least 32 KiB for banks 0..=3
        if flash.len() < 32768 {
            flash.resize(32768, 0xFF);
        }
        let mut cart = Self {
            flash,
            page_banks: [0, 1, 2, 3],
            ext_io_unlocked: false,
            unlock_armed: false,
            sys_status: 1, // READY=1
            sys_errcode: 0,
            reg_bank_lo: 0,
            reg_bank_hi: 0,
            reg_bank_page: 3,
            xfer_regs: [0; 16],
            xfer_ctrl: 0,
            xfer_err: false,
            chip: SoundChip::new(),
            midi: MidiRouter::new(),
            seq: SmfSequencer::new(),
            blk_l: [0; BLOCK_SIZE],
            blk_r: [0; BLOCK_SIZE],
            blk_m: [0; BLOCK_SIZE],
            blk_pos: BLOCK_SIZE,
            prev_l: 0,
            prev_r: 0,
            curr_l: 0,
            curr_r: 0,
            phase_fp: 0,
        };
        cart.reset();
        cart
    }

    pub fn reset(&mut self) {
        self.page_banks = [0, 1, 2, 3];
        self.ext_io_unlocked = false;
        self.unlock_armed = false;
        self.sys_status = 1;
        self.sys_errcode = 0;
        self.reg_bank_lo = 0;
        self.reg_bank_hi = 0;
        self.reg_bank_page = 3;
        self.xfer_regs = [0; 16];
        self.xfer_ctrl = 0;
        self.xfer_err = false;
        self.chip.reset();
        self.midi.reset();
        self.seq.reset();
        self.blk_pos = BLOCK_SIZE;
        self.prev_l = 0;
        self.prev_r = 0;
        self.curr_l = 0;
        self.curr_r = 0;
        self.phase_fp = 0;
    }

    fn read_flash_byte(&self, bank: u16, ofs: u16) -> u8 {
        let addr = ((bank as usize) << 13) | ((ofs as usize) & 0x1FFF);
        if addr < self.flash.len() {
            self.flash[addr]
        } else {
            0xFF
        }
    }

    fn xfer_word(&self, i: usize) -> usize {
        (self.xfer_regs[i] as usize)
            | ((self.xfer_regs[i + 1] as usize) << 8)
            | ((self.xfer_regs[i + 2] as usize) << 16)
    }

    fn execute_xfer(&mut self, ctrl: u8) {
        let src = self.xfer_word(0);
        let target_id = ctrl & 7;
        self.xfer_err = false;

        if target_id == 4 {
            // Target 4: .tscbnk bulk load (HEADER + META + PATCH + SAMPLE + PCM + apply_bank)
            if src + 9280 > self.flash.len() {
                self.xfer_err = true;
                self.xfer_ctrl = ctrl & 0x7F;
                return;
            }
            let hdr = &self.flash[src..src + 64];
            let magic = u32::from_le_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]);
            let ver = u32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]);
            let pcm_len = u32::from_le_bytes([hdr[8], hdr[9], hdr[10], hdr[11]]) as usize;
            if magic != 0x4243_5354
                || ver != 1
                || pcm_len > PCM_SIZE
                || src + 9280 + pcm_len > self.flash.len()
            {
                self.xfer_err = true;
                self.xfer_ctrl = ctrl & 0x7F;
                return;
            }
            self.chip.silence();
            self.midi.header.copy_from_slice(hdr);
            self.midi
                .meta
                .copy_from_slice(&self.flash[src + 64..src + 1088]);
            self.chip.load_region(
                DataTarget::Patch,
                0,
                &self.flash[src + 1088..src + 5184],
            );
            self.chip.load_region(
                DataTarget::SampleTable,
                0,
                &self.flash[src + 5184..src + 9280],
            );
            if pcm_len > 0 {
                self.chip.load_region(
                    DataTarget::Pcm,
                    0,
                    &self.flash[src + 9280..src + 9280 + pcm_len],
                );
            }
            self.midi.bank_loaded = true;
            self.midi.apply_bank(&mut self.chip);
            self.xfer_ctrl = ctrl & 0x7F;
            return;
        }

        let len = self.xfer_word(4);
        let raw_dst = self.xfer_word(8);
        let (target, dst, cap) = match target_id {
            0 => (DataTarget::Pcm, raw_dst & 0x3FFFF, PCM_SIZE),
            1 => (DataTarget::SampleTable, raw_dst, SAMPLE_TABLE_SIZE),
            2 => (DataTarget::Patch, raw_dst, PATCH_TABLE_SIZE),
            3 => (DataTarget::Seq, raw_dst, SEQ_SIZE),
            _ => {
                self.xfer_err = true;
                self.xfer_ctrl = ctrl & 0x7F;
                return;
            }
        };
        if len == 0 || dst + len > cap || src + len > self.flash.len() {
            self.xfer_err = true;
            self.xfer_ctrl = ctrl & 0x7F;
            return;
        }
        let data = self.flash[src..src + len].to_vec();
        if !self.chip.load_region(target, dst, &data) {
            self.xfer_err = true;
        }
        self.xfer_ctrl = ctrl & 0x7F;
    }

    pub fn read_sound_reg(&self, off: u16) -> u8 {
        match off {
            0x000 => {
                let err = if self.xfer_err { 0x80 } else { 0 };
                err | self.seq.status | (self.chip.read_reg(0x000) & 0x80)
            }
            0x023 => self.xfer_ctrl,
            0x060..=0x07F => self.seq.read_telem(off, &self.midi),
            _ => self.chip.read_reg(off),
        }
    }

    fn write_sound_reg(&mut self, off: u16, val: u8) {
        if (0x020..=0x02A).contains(&off) {
            if off == 0x023 {
                self.xfer_ctrl = val;
                if (val & 0x80) != 0 {
                    self.execute_xfer(val);
                }
            } else {
                self.xfer_regs[(off & 0x0F) as usize] = val;
            }
            return;
        }
        self.xfer_err = false;
        if off == reg::SEQ_CMD
            || off == reg::SEQ_FLAGS
            || (reg::SEQ_ADDR_0..=reg::SEQ_ADDR_2).contains(&off)
        {
            self.seq.write_reg(off, val);
        }
        self.chip.write_reg(off, val);
    }

    fn read_sys_reg(&self, off: u8) -> u8 {
        match off {
            0x00 => self.sys_status,
            0x01 => self.sys_errcode,
            0x11 => self.reg_bank_hi,
            _ => 0,
        }
    }

    fn write_sys_reg(&mut self, off: u8, val: u8) {
        match off {
            0x10 => self.reg_bank_lo = val,
            0x11 => {
                self.reg_bank_hi = val & 0x7F;
                if (val & 0x80) != 0 {
                    let bnum = (self.reg_bank_lo as u16) | (((val & 0x7F) as u16) << 8);
                    if (2..=5).contains(&self.reg_bank_page) {
                        self.page_banks[(self.reg_bank_page - 2) as usize] = bnum;
                        self.sys_status &= !0x80;
                    } else {
                        self.sys_status |= 0x80;
                        self.sys_errcode = 1;
                    }
                }
            }
            0x12 => self.reg_bank_page = val,
            _ => {}
        }
    }

    pub fn read(&self, addr: u16) -> u8 {
        if !(0x4000..=0xBFFF).contains(&addr) {
            return 0xFF;
        }
        if self.ext_io_unlocked && (0x5000..=0x52FF).contains(&addr) {
            if addr < 0x5100 {
                return self.read_sys_reg((addr & 0xFF) as u8);
            }
            return self.read_sound_reg(addr - 0x5100);
        }
        let page = ((addr - 0x4000) >> 13) as usize;
        self.read_flash_byte(self.page_banks[page], addr & 0x1FFF)
    }

    pub fn write(&mut self, addr: u16, val: u8) {
        if !(0x4000..=0xBFFF).contains(&addr) {
            return;
        }
        if addr == 0x5FFF {
            if val == 0x55 {
                self.unlock_armed = true;
            } else if val == 0xAA && self.unlock_armed {
                self.ext_io_unlocked = true;
                self.unlock_armed = false;
            } else {
                self.unlock_armed = false;
                if val == 0x00 {
                    self.ext_io_unlocked = false;
                }
            }
        } else if self.ext_io_unlocked && (0x5000..=0x52FF).contains(&addr) {
            if addr < 0x5100 {
                self.write_sys_reg((addr & 0xFF) as u8, val);
            } else {
                self.write_sound_reg(addr - 0x5100, val);
            }
        } else if (0x6000..=0x7FFF).contains(&addr) {
            let page = ((addr - 0x6000) >> 11) as usize;
            self.page_banks[page] = val as u16;
        }
    }

    fn next_48k_sample(&mut self) -> (i16, i16) {
        if self.blk_pos >= BLOCK_SIZE {
            self.seq.step(&self.flash, &mut self.midi, &mut self.chip);
            self.chip
                .render_block_into(&mut self.blk_l, &mut self.blk_r, &mut self.blk_m);
            self.blk_pos = 0;
        }
        let s = (self.blk_l[self.blk_pos], self.blk_r[self.blk_pos]);
        self.blk_pos += 1;
        s
    }

    /// Render `frames` stereo samples (interleaved L, R) into `out` at `sample_rate` Hz.
    pub fn render_audio(&mut self, out: &mut [i32], frames: usize, sample_rate: u32) {
        let sr = if sample_rate == 0 {
            SAMPLE_RATE
        } else {
            sample_rate
        };
        if sr == SAMPLE_RATE {
            for i in 0..frames {
                let (l, r) = self.next_48k_sample();
                out[i * 2] = l as i32;
                out[i * 2 + 1] = r as i32;
            }
            return;
        }
        let step_fp = (((SAMPLE_RATE as u64) << 16) / (sr as u64)) as u32;
        for i in 0..frames {
            while self.phase_fp >= 0x10000 {
                self.phase_fp -= 0x10000;
                self.prev_l = self.curr_l;
                self.prev_r = self.curr_r;
                let (nl, nr) = self.next_48k_sample();
                self.curr_l = nl;
                self.curr_r = nr;
            }
            let frac = self.phase_fp as i64;
            let l = (self.prev_l as i64) + (((self.curr_l as i64 - self.prev_l as i64) * frac) >> 16);
            let r = (self.prev_r as i64) + (((self.curr_r as i64 - self.prev_r as i64) * frac) >> 16);
            out[i * 2] = l as i32;
            out[i * 2 + 1] = r as i32;
            self.phase_fp += step_fp;
        }
    }

    pub fn page_bank(&self, page_idx: usize) -> u16 {
        self.page_banks.get(page_idx).copied().unwrap_or(0)
    }

    pub fn is_unlocked(&self) -> bool {
        self.ext_io_unlocked
    }
}

// ---------------------------------------------------------------------------
// C ABI Exports
// ---------------------------------------------------------------------------
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsc_msx_create(
    flash_data: *const u8,
    flash_size: u32,
) -> *mut TscMsxCart {
    let data = if flash_data.is_null() || flash_size == 0 {
        &[]
    } else {
        unsafe { slice::from_raw_parts(flash_data, flash_size as usize) }
    };
    Box::into_raw(Box::new(TscMsxCart::new(data)))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsc_msx_destroy(cart: *mut TscMsxCart) {
    if !cart.is_null() {
        unsafe {
            drop(Box::from_raw(cart));
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsc_msx_reset(cart: *mut TscMsxCart) {
    if let Some(c) = unsafe { cart.as_mut() } {
        c.reset();
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsc_msx_read(cart: *mut TscMsxCart, addr: u16) -> u8 {
    match unsafe { cart.as_ref() } {
        Some(c) => c.read(addr),
        None => 0xFF,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsc_msx_peek(cart: *const TscMsxCart, addr: u16) -> u8 {
    match unsafe { cart.as_ref() } {
        Some(c) => c.read(addr),
        None => 0xFF,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsc_msx_write(cart: *mut TscMsxCart, addr: u16, val: u8) {
    if let Some(c) = unsafe { cart.as_mut() } {
        c.write(addr, val);
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsc_msx_render_audio(
    cart: *mut TscMsxCart,
    out_stereo: *mut i32,
    frames: u32,
    sample_rate: u32,
) {
    if out_stereo.is_null() || frames == 0 {
        return;
    }
    if let Some(c) = unsafe { cart.as_mut() } {
        let buf = unsafe { slice::from_raw_parts_mut(out_stereo, (frames as usize) * 2) };
        c.render_audio(buf, frames as usize, sample_rate);
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsc_msx_read_sound_reg(cart: *const TscMsxCart, off: u16) -> u8 {
    match unsafe { cart.as_ref() } {
        Some(c) => c.read_sound_reg(off),
        None => 0,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsc_msx_get_page_bank(cart: *const TscMsxCart, page_idx: u8) -> u32 {
    match unsafe { cart.as_ref() } {
        Some(c) => c.page_bank(page_idx as usize) as u32,
        None => 0,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tsc_msx_is_unlocked(cart: *const TscMsxCart) -> u8 {
    match unsafe { cart.as_ref() } {
        Some(c) => u8::from(c.is_unlocked()),
        None => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_test_bnk() -> Vec<u8> {
        let mut bnk = vec![0u8; 9280];
        bnk[0..4].copy_from_slice(b"TSCB");
        bnk[4..8].copy_from_slice(&1u32.to_le_bytes());
        bnk[8..12].copy_from_slice(&0u32.to_le_bytes()); // 0 user PCM (uses built-in sine 240)
        // Route Ch 0 -> 4 voices, Ch 1 -> 2 voices
        bnk[16] = 4;
        bnk[17] = 2;
        // Patch 0: built-in sine 240, EG0 volume sustain 127
        let p0 = 1088;
        bnk[p0] = 240; // built-in Sine
        bnk[p0 + 1] = 0; // level 0
        bnk[p0 + 16..p0 + 21].copy_from_slice(&[0, 0, 0, 0, 20]); // EG0 time
        bnk[p0 + 21..p0 + 26].copy_from_slice(&[127, 127, 127, 127, 0]); // EG0 level
        bnk[p0 + 49] = 0x01; // slot0: EG0 -> Vol
        bnk[p0 + 50] = 127;
        bnk[p0 + 51] = 0xC0;
        bnk[p0 + 53] = 0xC0;
        bnk[p0 + 55] = 0xC0;
        bnk
    }

    fn build_ab_smf() -> Vec<u8> {
        let mut trk = Vec::new();
        // Tempo = 150 BPM (400,000 us/q = 0x061A80)
        trk.extend_from_slice(&[0x00, 0xFF, 0x51, 0x03, 0x06, 0x1A, 0x80]);
        // Marker A at tick 0
        trk.extend_from_slice(&[0x00, 0xFF, 0x06, 0x01, b'A']);
        // Note On ch0 A4 vel 100
        trk.extend_from_slice(&[0x00, 0x90, 69, 100]);
        // Delta 48 ticks (0.1s at 150 BPM, 192 PPQN): Note Off + Marker B
        trk.extend_from_slice(&[48, 0x80, 69, 0]);
        trk.extend_from_slice(&[0x00, 0xFF, 0x06, 0x01, b'B']);
        trk.extend_from_slice(&[0x00, 0xFF, 0x2F, 0x00]);

        let mut smf = Vec::new();
        smf.extend_from_slice(b"MThd");
        smf.extend_from_slice(&6u32.to_be_bytes());
        smf.extend_from_slice(&0u16.to_be_bytes());
        smf.extend_from_slice(&1u16.to_be_bytes());
        smf.extend_from_slice(&192u16.to_be_bytes());
        smf.extend_from_slice(b"MTrk");
        smf.extend_from_slice(&(trk.len() as u32).to_be_bytes());
        smf.extend_from_slice(&trk);
        smf
    }

    #[test]
    fn unlock_xfer_smf_and_telemetry_isolation() {
        let bnk = build_test_bnk();
        let smf = build_ab_smf();
        let bnk_off = 0x8000usize;
        let smf_off = 0x10000usize;
        let mut flash = vec![0xFFu8; 0x20000];
        flash[0] = b'A';
        flash[1] = b'B';
        flash[0x1000] = 0x42; // ROM byte at $5000 before unlock
        flash[bnk_off..bnk_off + bnk.len()].copy_from_slice(&bnk);
        flash[smf_off..smf_off + smf.len()].copy_from_slice(&smf);

        let mut cart = TscMsxCart::new(&flash);
        // Locked by default: $5000 returns ROM data, BIOS RAM scan safe
        assert!(!cart.is_unlocked());
        assert_eq!(cart.read(0x5000), 0x42);

        // Unlock via $55 -> $AA at $5FFF
        cart.write(0x5FFF, 0x55);
        cart.write(0x5FFF, 0xAA);
        assert!(cart.is_unlocked());
        assert_eq!(cart.read(0x5000), 0x01); // SYS STATUS READY

        // XFER target=4 (.tscbnk bulk load)
        cart.write(0x5120, (bnk_off & 0xFF) as u8);
        cart.write(0x5121, ((bnk_off >> 8) & 0xFF) as u8);
        cart.write(0x5122, ((bnk_off >> 16) & 0xFF) as u8);
        cart.write(0x5123, 0x84);
        assert_eq!(cart.read(0x5100) & 0x81, 0);

        // Before SMF play: ALL sequencer telemetry registers ($5160..=$517F) must read 0!
        for addr in 0x5160..=0x517Fu16 {
            assert_eq!(cart.read(addr), 0, "seq reg {addr:#x} must be 0 when idle");
        }

        // Play SMF from Flash with A/B loop enabled
        cart.write(0x5148, (smf_off & 0xFF) as u8);
        cart.write(0x5149, ((smf_off >> 8) & 0xFF) as u8);
        cart.write(0x514A, ((smf_off >> 16) & 0xFF) as u8);
        cart.write(0x5131, 0x03); // Flash | A/B loop
        cart.write(0x5130, 0x01); // Play

        let mut audio = vec![0i32; 4800 * 2]; // 100 ms + loop
        cart.render_audio(&mut audio, 4800, 48000);
        // Verify sound produced and telemetry populated
        assert!(audio.iter().any(|&s| s.abs() > 1000));
        assert_eq!(cart.read(0x5160), 1); // SEQ_TYPE = SMF
        assert_eq!(cart.read(0x5161), 1); // SEQ_STATE = Playing
        let bpm = u16::from_le_bytes([cart.read(0x5162), cart.read(0x5163)]);
        assert_eq!(bpm, 150);
        assert_eq!(cart.read(0x5170), 0x80); // Voice 0 -> Ch 0
        assert_eq!(cart.read(0x5174), 0x81); // Voice 4 -> Ch 1
        assert_eq!(cart.read(0x5176), 0x00); // Voice 6 unassigned
        assert!(cart.read(0x5106) > 30, "MASTER_PEAK_M = {}", cart.read(0x5106)); // MASTER_PEAK_M
        assert!(cart.read(0x5190) >= 1); // VOICE_TRIG_SEQ[0]

        // Render another 100 ms to confirm A/B loop increments SEQ_LOOP_CNT
        cart.render_audio(&mut audio, 4800, 48000);
        assert!(cart.read(0x5164) >= 1, "expected A/B loop count >= 1");

        // Stop SMF -> sequencer telemetry MUST immediately read all 0x00 again!
        cart.write(0x5130, 0x00);
        cart.render_audio(&mut audio, 32, 48000);
        for addr in 0x5160..=0x517Fu16 {
            assert_eq!(
                cart.read(addr),
                0,
                "seq reg {addr:#x} must be 0 after stop"
            );
        }
        // Synth core telemetry still works in direct mode
        assert!(cart.read(0x5190) >= 1);
    }
}
