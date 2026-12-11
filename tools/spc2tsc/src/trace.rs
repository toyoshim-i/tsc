//! Cycle-accurate SPC700 + S-SMP timer + S-DSP register tracer.
//!
//! Runs the SPC700 sound driver embedded inside an `.spc` file using `rsemu-cpu-spc700`
//! and records every S-DSP voice event (`KeyOn`, `KeyOff`, `Pitch`, `Volume`, `Echo`)
//! at exact SPC700 cycle timestamps (1.024 MHz).

use rsemu_cpu_spc700::{Bus, Core, Mode};

pub const SPC_CLOCK_HZ: u64 = 1_024_000;
const SPC_ARAM_OFFSET: usize = 0x100;
const SPC_ARAM_SIZE: usize = 0x10000;
const SPC_DSP_OFFSET: usize = 0x10100;
const SPC_DSP_SIZE: usize = 0x80;
const SPC_EXTRA_RAM_OFFSET: usize = 0x101C0;

/// Standard 64-byte SNES SPC700 IPL boot ROM (`$FFC0..=$FFFF`).
const DEFAULT_IPL_ROM: [u8; 64] = [
    0xCD, 0xEF, 0xBD, 0xE8, 0x00, 0xC6, 0x1D, 0xD0, 0xFC, 0x8F, 0xAA, 0xF4, 0x8F, 0xBB, 0xF5,
    0x78, 0xCC, 0xF4, 0xD0, 0xFB, 0x2F, 0x19, 0xEB, 0xF4, 0xD0, 0xFC, 0x7E, 0xF4, 0xD0, 0x0B,
    0xE4, 0xF5, 0xCB, 0xF4, 0xD7, 0x00, 0xFC, 0xD0, 0xF3, 0xAB, 0x01, 0x10, 0xEF, 0x7E, 0xF4,
    0x10, 0xEB, 0xBA, 0xF6, 0xDA, 0x00, 0xBA, 0xF4, 0xC4, 0xF4, 0xDD, 0x5D, 0xD0, 0xDB, 0x1F,
    0x00, 0x00, 0xC0, 0xFF,
];

/// Instrument signature observed when an S-DSP voice is keyed on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct VoiceInstrument {
    pub srcn: u8,
    pub adsr1: u8,
    pub adsr2: u8,
    pub gain: u8,
    pub noise: bool,
}

/// A single timed S-DSP voice event captured during SPC700 execution.
#[derive(Debug, Clone, Copy)]
pub struct TraceEvent {
    /// Timestamp in SPC700 CPU cycles (`1_024_000` Hz).
    pub cycle: u64,
    /// S-DSP voice index `0..8`.
    pub voice: u8,
    pub kind: TraceEventKind,
}

#[derive(Debug, Clone, Copy)]
pub enum TraceEventKind {
    KeyOn {
        inst: VoiceInstrument,
        pitch: u16,
        vol_l: i8,
        vol_r: i8,
        echo: bool,
    },
    KeyOff,
    Pitch {
        pitch: u16,
    },
    Volume {
        vol_l: i8,
        vol_r: i8,
        gain_scale: u8,
    },
    Echo {
        echo: bool,
    },
}

/// Captured echo register snapshot from active playback.
#[derive(Debug, Clone, Copy)]
pub struct EchoSnapshot {
    pub evol_l: i8,
    pub evol_r: i8,
    pub efb: i8,
    pub edl: u8,
}

/// Complete trace result from running an `.spc` file.
#[derive(Debug)]
pub struct SpcTrace {
    pub events: Vec<TraceEvent>,
    pub total_cycles: u64,
    pub echo: EchoSnapshot,
    pub dir_page: u8,
    pub aram_final: Box<[u8; SPC_ARAM_SIZE]>,
}

/// Parse song duration in seconds from the ID666 tag, if present and valid.
pub fn parse_id666_duration_secs(data: &[u8]) -> Option<u32> {
    if data.len() < 0xB0 || data[0x23] != 26 {
        return None;
    }
    // Text format: 3 ASCII digits at 0xA9..0xAC (e.g. "120" or "90\0")
    let slice = &data[0xA9..0xAC];
    if slice.iter().all(|&b| b.is_ascii_digit() || b == 0 || b == b' ') {
        let s: String = slice
            .iter()
            .filter(|&&b| b.is_ascii_digit())
            .map(|&b| b as char)
            .collect();
        if let Ok(secs) = s.parse::<u32>()
            && (1..=600).contains(&secs)
        {
            return Some(secs);
        }
    }
    // Binary format fallback: 3-byte little-endian integer at 0xA9..0xAC
    let bin = (data[0xA9] as u32) | ((data[0xAA] as u32) << 8) | ((data[0xAB] as u32) << 16);
    if (1..=600).contains(&bin) {
        return Some(bin);
    }
    None
}

#[derive(Debug, Clone, Copy)]
struct SmpTimer {
    divider_period: u16,
    divider_acc: u16,
    enabled: bool,
    target: u16, // 1..=256 (0 in register means 256)
    stage2: u16,
    counter: u8, // 4-bit output 0..=15
}

impl SmpTimer {
    fn new(divider_period: u16, target_reg: u8, enabled: bool) -> Self {
        Self {
            divider_period,
            divider_acc: 0,
            enabled,
            target: if target_reg == 0 { 256 } else { target_reg as u16 },
            stage2: 0,
            counter: 0,
        }
    }

    fn set_target(&mut self, reg: u8) {
        self.target = if reg == 0 { 256 } else { reg as u16 };
    }

    fn set_enabled(&mut self, enable: bool) {
        if !self.enabled && enable {
            self.stage2 = 0;
            self.counter = 0;
        }
        self.enabled = enable;
    }

    fn read_counter(&mut self) -> u8 {
        let val = self.counter & 0x0F;
        self.counter = 0;
        val
    }

    #[inline]
    fn tick_cycle(&mut self) {
        self.divider_acc += 1;
        if self.divider_acc >= self.divider_period {
            self.divider_acc = 0;
            if self.enabled {
                self.stage2 += 1;
                if self.stage2 >= self.target {
                    self.stage2 = 0;
                    self.counter = (self.counter + 1) & 0x0F;
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct TrackedVoice {
    active: bool,
    pitch: u16,
    vol_l: i8,
    vol_r: i8,
    gain_scale: u8,
    echo: bool,
}

struct SmpBus {
    ram: Box<[u8; SPC_ARAM_SIZE]>,
    ipl_rom: [u8; 64],
    ipl_enabled: bool,
    dsp: [u8; SPC_DSP_SIZE],
    dsp_addr: u8,
    cpu_in: [u8; 4],
    cpu_out: [u8; 4],
    timers: [SmpTimer; 3],

    cycles: u64,
    dsp_poll_acc: u16,
    kon_pending: u8,
    kof_pending: u8,
    voices: [TrackedVoice; 8],
    events: Vec<TraceEvent>,
    echo: EchoSnapshot,
    dir_page: u8,
}

impl SmpBus {
    fn from_spc(data: &[u8]) -> Self {
        let mut ram = Box::new([0u8; SPC_ARAM_SIZE]);
        ram.copy_from_slice(&data[SPC_ARAM_OFFSET..SPC_ARAM_OFFSET + SPC_ARAM_SIZE]);
        if data.len() >= SPC_EXTRA_RAM_OFFSET + 64 {
            ram[0xFFC0..0x10000]
                .copy_from_slice(&data[SPC_EXTRA_RAM_OFFSET..SPC_EXTRA_RAM_OFFSET + 64]);
        }

        let mut dsp = [0u8; SPC_DSP_SIZE];
        dsp.copy_from_slice(&data[SPC_DSP_OFFSET..SPC_DSP_OFFSET + SPC_DSP_SIZE]);

        let control = ram[0xF1];
        let ipl_enabled = (control & 0x80) != 0;
        let dsp_addr = ram[0xF2];
        let cpu_in = [ram[0xF4], ram[0xF5], ram[0xF6], ram[0xF7]];
        let timers = [
            SmpTimer::new(128, ram[0xFA], (control & 0x01) != 0),
            SmpTimer::new(128, ram[0xFB], (control & 0x02) != 0),
            SmpTimer::new(16, ram[0xFC], (control & 0x04) != 0),
        ];

        let echo = EchoSnapshot {
            evol_l: dsp[0x2C] as i8,
            evol_r: dsp[0x3C] as i8,
            efb: dsp[0x0D] as i8,
            edl: dsp[0x7D] & 0x0F,
        };
        let dir_page = dsp[0x5D];

        let mut bus = Self {
            ram,
            ipl_rom: DEFAULT_IPL_ROM,
            ipl_enabled,
            dsp,
            dsp_addr,
            cpu_in,
            cpu_out: [0; 4],
            timers,
            cycles: 0,
            dsp_poll_acc: 0,
            kon_pending: 0,
            kof_pending: 0,
            voices: [TrackedVoice::default(); 8],
            events: Vec::new(),
            echo,
            dir_page,
        };

        // Trigger any voices already sounding at the SPC snapshot (t = 0):
        // either KON is already asserted or ENVX > 0 with non-zero pitch & volume.
        let mut init_kon = 0u8;
        let kof0 = bus.dsp[0x5C];
        for v in 0..8usize {
            let bit = 1u8 << v;
            let base = v * 0x10;
            let pitch = bus.voice_pitch(v);
            let vol_l = bus.dsp[base];
            let vol_r = bus.dsp[base + 1];
            let envx = bus.dsp[base + 8];
            let kon0 = (bus.dsp[0x4C] & bit) != 0;
            if (kon0 || (envx > 0 && (kof0 & bit) == 0)) && pitch > 0 && (vol_l != 0 || vol_r != 0)
            {
                init_kon |= bit;
            }
        }
        if init_kon != 0 {
            bus.kon_pending = init_kon;
            bus.poll_dsp();
        }

        bus
    }

    fn voice_pitch(&self, v: usize) -> u16 {
        let base = v * 0x10;
        ((self.dsp[base + 2] as u16) | (((self.dsp[base + 3] & 0x3F) as u16) << 8)) & 0x3FFF
    }

    fn voice_gain_scale(&self, v: usize) -> u8 {
        let base = v * 0x10;
        let adsr1 = self.dsp[base + 5];
        if (adsr1 & 0x80) != 0 {
            127
        } else {
            let gain = self.dsp[base + 7];
            if (gain & 0x80) == 0 {
                // Direct GAIN: 7-bit level 0..=127
                gain & 0x7F
            } else {
                // Custom envelope GAIN (linear/bent/exp): treat as full scale
                127
            }
        }
    }

    #[inline]
    fn tick(&mut self) {
        self.cycles += 1;
        self.timers[0].tick_cycle();
        self.timers[1].tick_cycle();
        self.timers[2].tick_cycle();

        // S-DSP polls KON/KOF every 2 samples = 64 SPC700 cycles (16 kHz).
        self.dsp_poll_acc += 1;
        if self.dsp_poll_acc >= 64 {
            self.dsp_poll_acc = 0;
            self.poll_dsp();
        }
    }

    fn poll_dsp(&mut self) {
        let flg = self.dsp[0x6C];
        let soft_reset = (flg & 0x80) != 0;
        let eon = self.dsp[0x4D];
        let non = self.dsp[0x3D];
        let kof_now = self.kof_pending | self.dsp[0x5C];
        let kon_now = self.kon_pending;
        self.kon_pending = 0;
        self.kof_pending = 0;

        // Track active echo parameters whenever EVOL is non-zero.
        let evol_l = self.dsp[0x2C] as i8;
        let evol_r = self.dsp[0x3C] as i8;
        if evol_l != 0 || evol_r != 0 {
            self.echo = EchoSnapshot {
                evol_l,
                evol_r,
                efb: self.dsp[0x0D] as i8,
                edl: self.dsp[0x7D] & 0x0F,
            };
        }
        self.dir_page = self.dsp[0x5D];

        for v in 0..8usize {
            let bit = 1u8 << v;
            let base = v * 0x10;

            if soft_reset {
                if self.voices[v].active {
                    self.voices[v].active = false;
                    self.events.push(TraceEvent {
                        cycle: self.cycles,
                        voice: v as u8,
                        kind: TraceEventKind::KeyOff,
                    });
                }
                continue;
            }

            let is_kon = (kon_now & bit) != 0;
            let is_kof = (kof_now & bit) != 0;

            if is_kon {
                let srcn = self.dsp[base + 4];
                let adsr1 = self.dsp[base + 5];
                let adsr2 = self.dsp[base + 6];
                let gain = self.dsp[base + 7];
                let pitch = self.voice_pitch(v);
                let vol_l = self.dsp[base] as i8;
                let vol_r = self.dsp[base + 1] as i8;
                let gain_scale = self.voice_gain_scale(v);
                let echo = (eon & bit) != 0;
                let noise = (non & bit) != 0;

                // Clear ENDX bit for this voice
                self.dsp[0x7C] &= !bit;

                self.voices[v] = TrackedVoice {
                    active: true,
                    pitch,
                    vol_l,
                    vol_r,
                    gain_scale,
                    echo,
                };
                self.events.push(TraceEvent {
                    cycle: self.cycles,
                    voice: v as u8,
                    kind: TraceEventKind::KeyOn {
                        inst: VoiceInstrument {
                            srcn,
                            adsr1,
                            adsr2,
                            gain,
                            noise,
                        },
                        pitch,
                        vol_l,
                        vol_r,
                        echo,
                    },
                });
                continue;
            }

            if is_kof && self.voices[v].active {
                self.voices[v].active = false;
                self.events.push(TraceEvent {
                    cycle: self.cycles,
                    voice: v as u8,
                    kind: TraceEventKind::KeyOff,
                });
                continue;
            }

            if self.voices[v].active {
                let pitch = self.voice_pitch(v);
                if pitch != self.voices[v].pitch {
                    self.voices[v].pitch = pitch;
                    self.events.push(TraceEvent {
                        cycle: self.cycles,
                        voice: v as u8,
                        kind: TraceEventKind::Pitch { pitch },
                    });
                }

                let vol_l = self.dsp[base] as i8;
                let vol_r = self.dsp[base + 1] as i8;
                let gain_scale = self.voice_gain_scale(v);
                if vol_l != self.voices[v].vol_l
                    || vol_r != self.voices[v].vol_r
                    || gain_scale != self.voices[v].gain_scale
                {
                    self.voices[v].vol_l = vol_l;
                    self.voices[v].vol_r = vol_r;
                    self.voices[v].gain_scale = gain_scale;
                    self.events.push(TraceEvent {
                        cycle: self.cycles,
                        voice: v as u8,
                        kind: TraceEventKind::Volume {
                            vol_l,
                            vol_r,
                            gain_scale,
                        },
                    });
                }

                let echo = (eon & bit) != 0;
                if echo != self.voices[v].echo {
                    self.voices[v].echo = echo;
                    self.events.push(TraceEvent {
                        cycle: self.cycles,
                        voice: v as u8,
                        kind: TraceEventKind::Echo { echo },
                    });
                }
            }
        }
    }

    fn write_dsp(&mut self, addr: u8, value: u8) {
        if addr >= 0x80 {
            return;
        }
        match addr {
            0x4C => {
                self.dsp[0x4C] = value;
                self.kon_pending |= value;
            }
            0x5C => {
                self.dsp[0x5C] = value;
                self.kof_pending |= value;
            }
            0x7C => {
                // Any write to ENDX clears all bits.
                self.dsp[0x7C] = 0;
            }
            _ => {
                self.dsp[addr as usize] = value;
            }
        }
    }
}

impl Bus for SmpBus {
    fn read(&mut self, addr: u16) -> u8 {
        self.tick();
        if (0x00F0..=0x00FF).contains(&addr) {
            match addr {
                0x00F0 | 0x00F1 => 0,
                0x00F2 => self.dsp_addr,
                0x00F3 => self.dsp[(self.dsp_addr & 0x7F) as usize],
                0x00F4..=0x00F7 => self.cpu_in[(addr - 0x00F4) as usize],
                0x00F8 | 0x00F9 => self.ram[addr as usize],
                0x00FA..=0x00FC => 0,
                0x00FD => self.timers[0].read_counter(),
                0x00FE => self.timers[1].read_counter(),
                0x00FF => self.timers[2].read_counter(),
                _ => unreachable!(),
            }
        } else if addr >= 0xFFC0 && self.ipl_enabled {
            self.ipl_rom[(addr - 0xFFC0) as usize]
        } else {
            self.ram[addr as usize]
        }
    }

    fn write(&mut self, addr: u16, value: u8) {
        self.tick();
        // On S-SMP, writes to $F0..$FF also write through to underlying RAM.
        self.ram[addr as usize] = value;
        if (0x00F0..=0x00FF).contains(&addr) {
            match addr {
                0x00F0 => {}
                0x00F1 => {
                    self.timers[0].set_enabled((value & 0x01) != 0);
                    self.timers[1].set_enabled((value & 0x02) != 0);
                    self.timers[2].set_enabled((value & 0x04) != 0);
                    if (value & 0x10) != 0 {
                        self.cpu_in[0] = 0;
                        self.cpu_in[1] = 0;
                    }
                    if (value & 0x20) != 0 {
                        self.cpu_in[2] = 0;
                        self.cpu_in[3] = 0;
                    }
                    self.ipl_enabled = (value & 0x80) != 0;
                }
                0x00F2 => self.dsp_addr = value,
                0x00F3 => self.write_dsp(self.dsp_addr, value),
                0x00F4..=0x00F7 => self.cpu_out[(addr - 0x00F4) as usize] = value,
                0x00F8 | 0x00F9 => {}
                0x00FA => self.timers[0].set_target(value),
                0x00FB => self.timers[1].set_target(value),
                0x00FC => self.timers[2].set_target(value),
                0x00FD..=0x00FF => {}
                _ => unreachable!(),
            }
        }
    }

    fn idle(&mut self) {
        self.tick();
    }
}

/// Run the SPC700 sound driver in `data` for `duration_secs` seconds and return all traced S-DSP events.
pub fn trace_spc(data: &[u8], duration_secs: f64) -> Result<SpcTrace, String> {
    if data.len() < SPC_DSP_OFFSET + SPC_DSP_SIZE {
        return Err("SPC data too short for tracing".to_string());
    }

    let mut core = Core::new();
    core.regs.pc = u16::from_le_bytes([data[0x25], data[0x26]]);
    core.regs.a = data[0x27];
    core.regs.x = data[0x28];
    core.regs.y = data[0x29];
    core.regs.psw = data[0x2A];
    core.regs.sp = data[0x2B];
    core.mode = Mode::Running;

    let mut bus = SmpBus::from_spc(data);
    let target_cycles = (duration_secs.max(0.1) * SPC_CLOCK_HZ as f64).round() as u64;

    while bus.cycles < target_cycles {
        core.step(&mut bus);
        if matches!(core.mode, Mode::Sleeping | Mode::Stopped) {
            break;
        }
    }

    // Close any voices still active at the end of the trace.
    let end_cycle = bus.cycles;
    for v in 0..8usize {
        if bus.voices[v].active {
            bus.voices[v].active = false;
            bus.events.push(TraceEvent {
                cycle: end_cycle,
                voice: v as u8,
                kind: TraceEventKind::KeyOff,
            });
        }
    }

    Ok(SpcTrace {
        events: bus.events,
        total_cycles: end_cycle,
        echo: bus.echo,
        dir_page: bus.dir_page,
        aram_final: bus.ram,
    })
}
