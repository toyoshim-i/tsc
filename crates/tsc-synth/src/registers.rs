//! Register offsets, memory region constants, and decoded data structures
//! matching the Cartridge Expansion Sound Chip specification.

pub const SAMPLE_RATE: u32 = 48_000;
pub const BLOCK_SIZE: usize = 32;
pub const NUM_VOICES: usize = 16;

pub const PCM_SIZE: usize = 256 * 1024;
/// Hidden built-in ROM waveforms (`240..=254`) appended immediately after the 256 KB user PCM SRAM.
pub const BUILTIN_SAMPLE_START: u8 = 240;
pub const BUILTIN_PCM_SIZE: usize = 15_008;
pub const PCM_TOTAL_SIZE: usize = PCM_SIZE + BUILTIN_PCM_SIZE;

pub const SAMPLE_TABLE_ENTRIES: usize = 256;
pub const SAMPLE_ENTRY_SIZE: usize = 16;
pub const SAMPLE_TABLE_SIZE: usize = SAMPLE_TABLE_ENTRIES * SAMPLE_ENTRY_SIZE;

pub const PATCH_COUNT: usize = 64;
pub const PATCH_SIZE: usize = 64;
pub const PATCH_TABLE_SIZE: usize = PATCH_COUNT * PATCH_SIZE;
pub const NUM_SLOTS: usize = 4;

pub const SEQ_SIZE: usize = 32 * 1024;

pub const NOISE_SAMPLE: u8 = 255;

/// Human-readable name for built-in chip waveform IDs `240..=255`.
pub fn builtin_sample_name(snum: u8) -> Option<&'static str> {
    match snum {
        240 => Some("Sine (FM)"),
        241 => Some("Half-Sine (FM)"),
        242 => Some("Abs-Sine (FM)"),
        243 => Some("Pulse-Sine (FM)"),
        244 => Some("Even-Sine (FM)"),
        245 => Some("Abs-Even-Sine (FM)"),
        246 => Some("Log-Saw (FM)"),
        247 => Some("Square 50%"),
        248 => Some("Pulse 25%"),
        249 => Some("Pulse 12.5%"),
        250 => Some("Triangle"),
        251 => Some("Saw"),
        252 => Some("NES Tri (4-bit)"),
        253 => Some("Pulse 6.25%"),
        254 => Some("Metallic Noise"),
        255 => Some("Noise (LFSR)"),
        _ => None,
    }
}

/// Hardware `SampleEntry` for built-in ROM waveforms `240..=254` in the hidden PCM tail.
pub fn builtin_sample_entry(snum: u8) -> Option<SampleEntry> {
    let base = PCM_SIZE as u32;
    let f16 = SampleEntry::FLAG_LOOP | SampleEntry::FLAG_16BIT;
    let f8 = SampleEntry::FLAG_LOOP;
    let (off, len, rate, flags) = match snum {
        240 => (0, 2048, 440 * 1024, f16),
        241 => (2048, 2048, 440 * 1024, f16),
        242 => (4096, 2048, 440 * 1024, f16),
        243 => (6144, 2048, 440 * 1024, f16),
        244 => (8192, 2048, 440 * 1024, f16),
        245 => (10240, 2048, 440 * 1024, f16),
        246 => (12288, 2048, 440 * 1024, f16),
        247 => (14336, 64, 440 * 64, f8),
        248 => (14400, 64, 440 * 64, f8),
        249 => (14464, 64, 440 * 64, f8),
        250 => (14528, 64, 440 * 64, f8),
        251 => (14592, 64, 440 * 64, f8),
        252 => (14656, 32, 440 * 32, f8),
        253 => (14688, 64, 440 * 64, f8),
        254 => (14752, 256, 24_000, f8),
        _ => return None,
    };
    Some(SampleEntry {
        start: base + off,
        loop_start: base + off,
        loop_end: base + off + len,
        rate,
        flags,
    })
}

/// Deterministically fills the hidden built-in ROM tail (`pcm[PCM_SIZE..PCM_TOTAL_SIZE]`)
/// using pure integer math from `tables::SINT` so Rust and Aun stay 100% bit-exact.
pub fn fill_builtin_pcm(pcm: &mut [u8]) {
    if pcm.len() < PCM_TOTAL_SIZE {
        return;
    }
    let sint = &crate::tables::SINT;
    let sine_1024 = |i: usize| -> i16 {
        let idx = (i >> 2) & 255;
        let frac = (i & 3) as i32;
        let s0 = sint[idx] as i32;
        let s1 = sint[(idx + 1) & 255] as i32;
        (s0 + (((s1 - s0) * frac) >> 2)) as i16
    };
    let mut write_i16 = |off: usize, i: usize, v: i16| {
        let p = PCM_SIZE + off + i * 2;
        let b = v.to_le_bytes();
        pcm[p] = b[0];
        pcm[p + 1] = b[1];
    };

    // 240..=246: OPL3 / MA-5 16-bit 1024-sample FM waveforms
    for i in 0..1024usize {
        let s = sine_1024(i);
        write_i16(0, i, s); // 240: Sine (WS0)
        write_i16(2048, i, if i < 512 { s } else { 0 }); // 241: Half-Sine (WS1)
        write_i16(4096, i, sine_1024(i & 511)); // 242: Abs-Sine (WS2)
        write_i16(6144, i, if (i & 256) == 0 { sine_1024(i & 255) } else { 0 }); // 243: Pulse-Sine (WS3)
        write_i16(8192, i, if i < 512 { sine_1024((i * 2) & 1023) } else { 0 }); // 244: Even-Sine (WS4)
        write_i16(10240, i, if i < 512 { sine_1024((i * 2) & 511) } else { 0 }); // 245: Abs-Even-Sine (WS5)
        let log_saw = if i < 512 {
            let t = (511 - i) as i32;
            ((t * t) >> 3) as i16
        } else {
            let t = (i - 512) as i32;
            (-((t * t) >> 3)) as i16
        };
        write_i16(12288, i, log_saw); // 246: Log-Saw (WS7)
    }

    // 247..=251, 253: Compact 8-bit 64-sample retro PSG waveforms
    for i in 0..64usize {
        pcm[PCM_SIZE + 14336 + i] = if i < 32 { 120i8 } else { -120i8 } as u8; // 247: Square 50%
        pcm[PCM_SIZE + 14400 + i] = if i < 16 { 120i8 } else { -120i8 } as u8; // 248: Pulse 25%
        pcm[PCM_SIZE + 14464 + i] = if i < 8 { 120i8 } else { -120i8 } as u8; // 249: Pulse 12.5%
        let tri: i32 = if i < 16 {
            (i as i32) * 8
        } else if i < 48 {
            127 - ((i as i32 - 16) * 8)
        } else {
            -128 + ((i as i32 - 48) * 8)
        };
        pcm[PCM_SIZE + 14528 + i] = (tri.clamp(-127, 127) as i8) as u8; // 250: Triangle
        pcm[PCM_SIZE + 14592 + i] = ((i as i32 * 4 - 126) as i8) as u8; // 251: Saw
        pcm[PCM_SIZE + 14688 + i] = if i < 4 { 120i8 } else { -120i8 } as u8; // 253: Pulse 6.25%
    }

    // 252: NES 2A03 4-bit 16-step triangle (32 samples)
    for i in 0..32usize {
        let step: i32 = if i < 16 { 15 - (i as i32) } else { (i as i32) - 16 };
        pcm[PCM_SIZE + 14656 + i] = ((step * 16 - 120) as i8) as u8;
    }

    // 254: Short-period 256-sample metallic noise (8-bit)
    let mut x: u32 = 0xACE1_1234;
    for i in 0..256usize {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        pcm[PCM_SIZE + 14752 + i] = (x >> 24) as u8;
    }
}

/// Sound block register offsets (relative to sound block base, e.g. `$5100` on Famicom).
pub mod reg {
    pub const SND_STATUS: u16 = 0x000;
    pub const SND_ERRCODE: u16 = 0x001;
    pub const VOICE_ACTIVE_LO: u16 = 0x002;
    pub const VOICE_ACTIVE_HI: u16 = 0x003;
    pub const MASTER_PEAK_L: u16 = 0x004;
    pub const MASTER_PEAK_R: u16 = 0x005;
    pub const MASTER_PEAK_M: u16 = 0x006;
    pub const SCOPE_SEQ: u16 = 0x007;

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
    pub const SEQ_FLAGS: u16 = 0x031;
    pub const SEQ_ADDR_0: u16 = 0x048;
    pub const SEQ_ADDR_1: u16 = 0x049;
    pub const SEQ_ADDR_2: u16 = 0x04A;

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

    // Sequencer-only telemetry (0x060..=0x07F; all 0x00 when no sequencer is active)
    pub const SEQ_TYPE: u16 = 0x060;
    pub const SEQ_STATE: u16 = 0x061;
    pub const SEQ_TEMPO_LO: u16 = 0x062;
    pub const SEQ_TEMPO_HI: u16 = 0x063;
    pub const SEQ_LOOP_CNT: u16 = 0x064;
    pub const SEQ_ELAPSED_0: u16 = 0x065;
    pub const SEQ_ELAPSED_1: u16 = 0x066;
    pub const SEQ_ELAPSED_2: u16 = 0x067;
    pub const SEQ_VOICE_CH_BASE: u16 = 0x070; // 0x070..=0x07F

    // Synth core telemetry (always available in TSC mode)
    pub const VOICE_METER_BASE: u16 = 0x080; // 0x080..=0x08F
    pub const VOICE_TRIG_SEQ_BASE: u16 = 0x090; // 0x090..=0x09F
    pub const SCOPE_WAVE_BASE: u16 = 0x0C0; // 0x0C0..=0x0FF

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
    pub pitch_depth: u8,
    pub amp_depth: u8,
    pub cutoff_depth: u8,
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
    /// EG index (0..=2, 3 = unused).
    pub eg: u8,
    /// Destination ID (0 = None / unused, 1..=8).
    pub dest: u8,
    /// Modulation depth (-128..=127, 127 = full scale).
    pub depth: i8,
}

/// Decoded 64-byte patch data (57 bytes active + 7 bytes reserved padding).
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
    pub slots: [Slot; NUM_SLOTS],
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
                pitch_depth: bytes[13].min(127),
                amp_depth: bytes[14].min(127),
                cutoff_depth: bytes[15].min(127),
            },
            eg: [EgParams::default(); 3],
            slots: [Slot::default(); NUM_SLOTS],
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

        for i in 0..NUM_SLOTS {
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
        b[13] = self.lfo.pitch_depth;
        b[14] = self.lfo.amp_depth;
        b[15] = self.lfo.cutoff_depth;

        for i in 0..3 {
            let base = 16 + i * 11;
            for k in 0..5 {
                b[base + k] = self.eg[i].time[k];
                b[base + 5 + k] = self.eg[i].level[k] as u8;
            }
            b[base + 10] = self.eg[i].ks;
        }

        for i in 0..NUM_SLOTS {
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

/// Matches the fixed-point quadratic knee in aun/synth/math.aun.
#[inline]
pub(crate) fn soft_clip16(x: i64) -> i16 {
    let sign = x >> 63;
    let magnitude = x ^ sign;
    let limited = magnitude.min(40_960);
    let excess = (limited - 24_576).max(0);
    let curved = limited - ((excess * excess + 32_767) >> 15);
    sat16(curved ^ sign)
}
