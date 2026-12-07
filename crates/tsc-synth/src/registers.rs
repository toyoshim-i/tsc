//! Register offsets, memory region constants, and decoded data structures
//! matching the Cartridge Expansion Sound Chip specification.

pub const SAMPLE_RATE: u32 = 48_000;
pub const BLOCK_SIZE: usize = 32;
pub const NUM_VOICES: usize = 16;

pub const PCM_SIZE: usize = 256 * 1024;
pub const SAMPLE_TABLE_ENTRIES: usize = 256;
pub const SAMPLE_ENTRY_SIZE: usize = 16;
pub const SAMPLE_TABLE_SIZE: usize = SAMPLE_TABLE_ENTRIES * SAMPLE_ENTRY_SIZE;

pub const PATCH_COUNT: usize = 64;
pub const PATCH_SIZE: usize = 65;
pub const PATCH_TABLE_SIZE: usize = PATCH_COUNT * PATCH_SIZE;

pub const SEQ_SIZE: usize = 32 * 1024;

pub const NOISE_SAMPLE: u8 = 255;

/// Sound block register offsets (relative to sound block base, e.g. `$5100` on Famicom).
pub mod reg {
    pub const SND_STATUS: u16 = 0x000;
    pub const SND_ERRCODE: u16 = 0x001;

    pub const XFER_SRC_0: u16 = 0x020;
    pub const XFER_SRC_1: u16 = 0x021;
    pub const XFER_SRC_2: u16 = 0x022;
    pub const XFER_CTRL: u16 = 0x023;
    pub const XFER_LEN_0: u16 = 0x024;
    pub const XFER_LEN_1: u16 = 0x025;
    pub const XFER_LEN_2: u16 = 0x026;
    pub const XFER_LEN_3: u16 = 0x027;
    pub const XFER_DST_0: u16 = 0x028;
    pub const XFER_DST_1: u16 = 0x029;
    pub const XFER_DST_2: u16 = 0x02A;

    pub const SEQ_CMD: u16 = 0x030;
    pub const SEQ_SONG: u16 = 0x031;

    pub const SFX_CTRL: u16 = 0x032;
    pub const SFX_VOLPAN: u16 = 0x033;
    pub const SFX_NUM: u16 = 0x034;
    pub const SFX_GROUP_BASE: u16 = 0x036; // 0x036..=0x03D (4 x u16 LE)

    pub const MASTER_VOL: u16 = 0x040;
    pub const REV_LEVEL: u16 = 0x041;
    pub const REV_TIME: u16 = 0x042;
    pub const REV_DAMP: u16 = 0x043;
    pub const REV_PREDLY: u16 = 0x044;

    pub const DATA_ADDR_0: u16 = 0x050;
    pub const DATA_ADDR_1: u16 = 0x051;
    pub const DATA_ADDR_2: u16 = 0x052;
    pub const DATA_TGT: u16 = 0x053;
    pub const DATA: u16 = 0x054;

    pub const VOICE_BASE: u16 = 0x100; // 0x100..=0x1FF (16 voices x 16 bytes)
    pub const VOICE_STRIDE: u16 = 16;

    /// Offsets within a voice's 16-byte register block.
    pub mod voice {
        pub const KEY: u16 = 0;
        pub const PATCH: u16 = 1;
        pub const PITCH_LO: u16 = 2;
        pub const PITCH_HI: u16 = 3;
        pub const VOLUME: u16 = 4;
        pub const PAN: u16 = 5;
        pub const FILTER_OFS: u16 = 6;
        pub const SEND: u16 = 7;
        pub const BEND_LO: u16 = 8;
        pub const BEND_HI: u16 = 9;
        pub const LFO_AMP: u16 = 10;
        pub const LFO_RATE: u16 = 11;
        pub const LINK: u16 = 12;
    }

    pub const fn voice_reg(voice: usize, field: u16) -> u16 {
        VOICE_BASE + (voice as u16) * VOICE_STRIDE + field
    }
}

/// Target memory regions selectable via `DATA_TGT` (and `XFER_CTRL`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum DataTarget {
    Pcm = 0,
    SampleTable = 1,
    Patch = 2,
    Seq = 3,
}

impl DataTarget {
    pub fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Pcm),
            1 => Some(Self::SampleTable),
            2 => Some(Self::Patch),
            3 => Some(Self::Seq),
            _ => None,
        }
    }
}

/// Decoded 16-byte sample table entry.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SampleEntry {
    /// Byte offset in PCM buffer (lower 18 bits).
    pub start: u32,
    /// Byte offset in PCM buffer (lower 18 bits).
    pub loop_start: u32,
    /// Byte offset in PCM buffer (lower 18 bits).
    pub loop_end: u32,
    /// Reference playback rate at A4 (Hz, 24-bit).
    pub rate: u32,
    /// Flags: bit0=loop, bit1=ping-pong, bit2=16-bit.
    pub flags: u8,
}

impl SampleEntry {
    pub const FLAG_LOOP: u8 = 1 << 0;
    pub const FLAG_PING_PONG: u8 = 1 << 1;
    pub const FLAG_16BIT: u8 = 1 << 2;

    pub fn from_bytes(bytes: &[u8]) -> Self {
        let start = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) & 0x3_FFFF;
        let loop_start = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) & 0x3_FFFF;
        let loop_end = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) & 0x3_FFFF;
        let rate = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], 0]);
        let flags = bytes[15];
        Self {
            start,
            loop_start,
            loop_end,
            rate,
            flags,
        }
    }

    pub fn to_bytes(self) -> [u8; SAMPLE_ENTRY_SIZE] {
        let mut b = [0u8; SAMPLE_ENTRY_SIZE];
        b[0..4].copy_from_slice(&(self.start & 0x3_FFFF).to_le_bytes());
        b[4..8].copy_from_slice(&(self.loop_start & 0x3_FFFF).to_le_bytes());
        b[8..12].copy_from_slice(&(self.loop_end & 0x3_FFFF).to_le_bytes());
        let r = self.rate.to_le_bytes();
        b[12] = r[0];
        b[13] = r[1];
        b[14] = r[2];
        b[15] = self.flags;
        b
    }

    #[inline]
    pub fn is_loop(&self) -> bool {
        (self.flags & Self::FLAG_LOOP) != 0
    }

    #[inline]
    pub fn is_ping_pong(&self) -> bool {
        (self.flags & Self::FLAG_PING_PONG) != 0
    }

    #[inline]
    pub fn is_16bit(&self) -> bool {
        (self.flags & Self::FLAG_16BIT) != 0
    }

    /// Sample unit index (byte offset / 2 for 16-bit, byte offset for 8-bit).
    #[inline]
    pub fn start_samples(&self) -> i64 {
        if self.is_16bit() {
            (self.start >> 1) as i64
        } else {
            self.start as i64
        }
    }

    #[inline]
    pub fn loop_start_samples(&self) -> i64 {
        if self.is_16bit() {
            (self.loop_start >> 1) as i64
        } else {
            self.loop_start as i64
        }
    }

    #[inline]
    pub fn loop_end_samples(&self) -> i64 {
        if self.is_16bit() {
            (self.loop_end >> 1) as i64
        } else {
            self.loop_end as i64
        }
    }

    /// Precomputed Q20 base increment: `((RATE as u64) << 20) / 48000`.
    #[inline]
    pub fn base_inc_q20(&self) -> u64 {
        ((self.rate as u64) << 20) / (SAMPLE_RATE as u64)
    }

    #[inline]
    pub fn is_valid(&self) -> bool {
        if self.rate == 0 {
            return false;
        }
        let s = self.start_samples();
        let ls = self.loop_start_samples();
        let le = self.loop_end_samples();
        if self.is_loop() {
            le > ls && le > s
        } else {
            le > s
        }
    }
}

/// Decoded 5-byte LFO parameters inside a patch.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LfoParams {
    pub mode: u8,
    pub rate: u8,
    pub amp: u8,
    pub pitch_depth: u8,
    pub amp_depth: u8,
}

impl LfoParams {
    #[inline]
    pub fn waveform(&self) -> u8 {
        self.mode & 0x07
    }

    #[inline]
    pub fn key_sync(&self) -> bool {
        (self.mode & (1 << 3)) != 0
    }

    #[inline]
    pub fn pitch_on(&self) -> bool {
        (self.mode & (1 << 4)) != 0
    }

    #[inline]
    pub fn amp_on(&self) -> bool {
        (self.mode & (1 << 5)) != 0
    }
}

/// Decoded 11-byte 5-stage Time/Level EG parameters inside a patch.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EgParams {
    /// Time codes [HOLD, ATTACK, DECAY1, DECAY2, RELEASE] (0..=127).
    pub time: [u8; 5],
    /// Levels [INITIAL, ATTACK, DECAY1, DECAY2(Sustain), RELEASE] (-128..=127).
    pub level: [i8; 5],
    /// Key scale (0..=3).
    pub ks: u8,
}

/// Decoded 2-byte modulation slot inside a patch.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Slot {
    /// Source EG index (0..=2, 3 = unused).
    pub eg: u8,
    /// Destination ID (0..=8).
    pub dest: u8,
    /// Modulation depth (-128..=127, 127 = full scale).
    pub depth: i8,
}

/// Decoded 65-byte patch data.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Patch {
    pub sample: u8,
    pub level: u8,
    pub filter_cutoff: u16,
    pub filter_mode: u8,
    pub filter_keytrack: i8,
    pub filter_reso: u8,
    pub pan: i8,
    pub send: u8,
    pub porta_time: u8,
    pub porta_mode: u8,
    pub lfo: LfoParams,
    pub eg: [EgParams; 3],
    pub slots: [Slot; 8],
}

impl Patch {
    pub fn from_bytes(bytes: &[u8]) -> Self {
        let mut p = Self {
            sample: bytes[0],
            level: bytes[1].min(127),
            filter_cutoff: u16::from_le_bytes([bytes[2], bytes[3]]),
            filter_mode: bytes[4],
            filter_keytrack: bytes[5] as i8,
            filter_reso: bytes[6].min(127),
            pan: (bytes[7] as i8).clamp(-64, 63),
            send: bytes[8].min(127),
            porta_time: bytes[9].min(127),
            porta_mode: bytes[10],
            lfo: LfoParams {
                mode: bytes[11],
                rate: bytes[12].min(127),
                amp: bytes[13].min(127),
                pitch_depth: bytes[14].min(127),
                amp_depth: bytes[15].min(127),
            },
            eg: [EgParams::default(); 3],
            slots: [Slot::default(); 8],
        };

        for i in 0..3 {
            let base = 16 + i * 11;
            let mut time = [0u8; 5];
            let mut level = [0i8; 5];
            for k in 0..5 {
                time[k] = bytes[base + k].min(127);
                level[k] = bytes[base + 5 + k] as i8;
            }
            p.eg[i] = EgParams {
                time,
                level,
                ks: bytes[base + 10].min(3),
            };
        }

        for i in 0..8 {
            let base = 49 + i * 2;
            let b0 = bytes[base];
            p.slots[i] = Slot {
                eg: (b0 >> 6) & 0x03,
                dest: b0 & 0x3F,
                depth: bytes[base + 1] as i8,
            };
        }

        p
    }

    pub fn to_bytes(self) -> [u8; PATCH_SIZE] {
        let mut b = [0u8; PATCH_SIZE];
        b[0] = self.sample;
        b[1] = self.level;
        b[2..4].copy_from_slice(&self.filter_cutoff.to_le_bytes());
        b[4] = self.filter_mode;
        b[5] = self.filter_keytrack as u8;
        b[6] = self.filter_reso;
        b[7] = self.pan as u8;
        b[8] = self.send;
        b[9] = self.porta_time;
        b[10] = self.porta_mode;
        b[11] = self.lfo.mode;
        b[12] = self.lfo.rate;
        b[13] = self.lfo.amp;
        b[14] = self.lfo.pitch_depth;
        b[15] = self.lfo.amp_depth;

        for i in 0..3 {
            let base = 16 + i * 11;
            for k in 0..5 {
                b[base + k] = self.eg[i].time[k];
                b[base + 5 + k] = self.eg[i].level[k] as u8;
            }
            b[base + 10] = self.eg[i].ks;
        }

        for i in 0..8 {
            let base = 49 + i * 2;
            b[base] = ((self.slots[i].eg & 0x03) << 6) | (self.slots[i].dest & 0x3F);
            b[base + 1] = self.slots[i].depth as u8;
        }

        b
    }

    /// Creates a raw one-shot patch for SFX playback as defined in the spec.
    pub fn sfx_oneshot(sample: u8) -> Self {
        let mut p = Self {
            sample,
            level: 0,
            filter_mode: 0, // through
            send: 0,
            ..Self::default()
        };
        for s in &mut p.slots {
            s.eg = 3; // unused
            s.dest = 0;
        }
        p
    }
}

#[inline]
pub fn sat16(x: i64) -> i16 {
    x.clamp(-32768, 32767) as i16
}
