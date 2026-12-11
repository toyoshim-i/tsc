//! Bit-exact 24kHz 8-line Hadamard FDN reverb (mono in, stereo out).

use crate::registers::{sat16, soft_clip16};
use crate::tables::{DAMPT, DECAYT, EXPG, SINT};

const AP_LEN: [usize; 4] = [114, 86, 306, 223];
const AP_GAIN: [i64; 4] = [24_576, 24_576, 20_480, 20_480];
const FDN_LEN: [usize; 8] = [601, 691, 797, 919, 1063, 1201, 1361, 1499];

#[derive(Debug, Clone)]
struct DelayLine {
    buf: Vec<i16>,
    write_pos: usize,
}

impl DelayLine {
    fn new(capacity: usize) -> Self {
        Self {
            buf: vec![0i16; capacity],
            write_pos: 0,
        }
    }

    fn reset(&mut self) {
        self.buf.fill(0);
        self.write_pos = 0;
    }

    #[inline]
    fn write(&mut self, sample: i16) {
        self.write_pos += 1;
        if self.write_pos >= self.buf.len() {
            self.write_pos = 0;
        }
        self.buf[self.write_pos] = sample;
    }

    /// Read `delay` samples after `write` has already been called for the current tick.
    /// `delay == 0` returns the sample just written.
    #[inline]
    fn read_after_write(&self, delay: usize) -> i64 {
        let len = self.buf.len();
        let idx = if self.write_pos >= delay {
            self.write_pos - delay
        } else {
            self.write_pos + len - delay
        };
        self.buf[idx] as i64
    }

    /// Read `delay` samples ago before `write` has been called for the current tick.
    /// `delay == 1` returns the sample written on the previous tick.
    #[inline]
    fn read_before_write(&self, delay: usize) -> i64 {
        debug_assert!(delay >= 1);
        self.read_after_write(delay - 1)
    }
}

#[inline]
fn hadamard8(h: &mut [i64; 8]) {
    for step in [1usize, 2, 4] {
        let mut i = 0;
        while i < 8 {
            for j in 0..step {
                let a = h[i + j];
                let b = h[i + j + step];
                h[i + j] = a + b;
                h[i + j + step] = a - b;
            }
            i += step * 2;
        }
    }
}

#[derive(Debug, Clone)]
pub struct Reverb {
    predelay: DelayLine,
    ap: [DelayLine; 4],
    lines: [DelayLine; 8],
    lp: [i64; 8],
    psi: [u32; 8],
    rl_prev1: i64,
    rl_prev2: i64,
    rr_prev1: i64,
    rr_prev2: i64,
}

impl Default for Reverb {
    fn default() -> Self {
        Self::new()
    }
}

impl Reverb {
    pub fn new() -> Self {
        Self {
            // Max Dp = 100 * 24 = 2400 -> need 2401 slots for write-then-read
            predelay: DelayLine::new(2401),
            ap: [
                DelayLine::new(AP_LEN[0] + 1),
                DelayLine::new(AP_LEN[1] + 1),
                DelayLine::new(AP_LEN[2] + 1),
                DelayLine::new(AP_LEN[3] + 1),
            ],
            // Modulated lines (0 and 4) read up to N + 9 samples back
            lines: [
                DelayLine::new(FDN_LEN[0] + 16),
                DelayLine::new(FDN_LEN[1] + 2),
                DelayLine::new(FDN_LEN[2] + 2),
                DelayLine::new(FDN_LEN[3] + 2),
                DelayLine::new(FDN_LEN[4] + 16),
                DelayLine::new(FDN_LEN[5] + 2),
                DelayLine::new(FDN_LEN[6] + 2),
                DelayLine::new(FDN_LEN[7] + 2),
            ],
            lp: [0; 8],
            psi: [0; 8],
            rl_prev1: 0,
            rl_prev2: 0,
            rr_prev1: 0,
            rr_prev2: 0,
        }
    }

    pub fn reset(&mut self) {
        self.predelay.reset();
        for ap in &mut self.ap {
            ap.reset();
        }
        for line in &mut self.lines {
            line.reset();
        }
        self.lp = [0; 8];
        self.psi = [0; 8];
        self.rl_prev1 = 0;
        self.rl_prev2 = 0;
        self.rr_prev1 = 0;
        self.rr_prev2 = 0;
    }

    /// Returns `(revL, revR)` for even 48kHz sample `2m`.
    #[inline]
    pub fn output_even(&self) -> (i64, i64) {
        (
            (self.rl_prev1 + self.rl_prev2) >> 1,
            (self.rr_prev1 + self.rr_prev2) >> 1,
        )
    }

    /// Returns `(revL, revR)` for odd 48kHz sample `2m + 1`.
    #[inline]
    pub fn output_odd(&self) -> (i64, i64) {
        (self.rl_prev1, self.rr_prev1)
    }

    /// Process one 24kHz reverb tick from two consecutive 48kHz `busS` samples.
    pub fn process_24k(
        &mut self,
        bus_s0: i64,
        bus_s1: i64,
        rev_level: u8,
        rev_time: u8,
        rev_damp: u8,
        rev_predly: u8,
    ) {
        let mut x = soft_clip16((bus_s0 + bus_s1) >> 1) as i64;

        // Predelay: Dp = min(REV_PREDLY, 100) * 24
        let dp = (rev_predly.min(100) as usize) * 24;
        self.predelay.write(x as i16);
        x = self.predelay.read_after_write(dp);

        // Input diffusion: 4 series allpass filters
        for i in 0..4 {
            let z = self.ap[i].read_before_write(AP_LEN[i]);
            let y = z - ((AP_GAIN[i] * x) >> 15);
            self.ap[i].write(sat16(x + ((AP_GAIN[i] * y) >> 15)));
            x = y;
        }

        // FDN: 8 delay lines
        let damp_c = DAMPT[rev_damp.min(127) as usize] as i64;
        let time_idx = rev_time.min(127) as usize;
        let mut o = [0i64; 8];
        let mut h = [0i64; 8];

        for j in 0..8 {
            if j == 0 || j == 4 {
                self.psi[j] = self.psi[j].wrapping_add(if j == 0 { 89_478 } else { 125_270 });
                let mod_q8 = ((SINT[(self.psi[j] >> 24) as usize] as i64) * 8) >> 7;
                let pos = (FDN_LEN[j] as i64) * 256 + mod_q8;
                let pos_int = (pos >> 8) as usize;
                let frac = pos & 255;
                let a = self.lines[j].read_before_write(pos_int);
                let b = self.lines[j].read_before_write(pos_int + 1);
                o[j] = (a * (256 - frac) + b * frac) >> 8;
            } else {
                o[j] = self.lines[j].read_before_write(FDN_LEN[j]);
            }

            self.lp[j] += ((o[j] - self.lp[j]) * damp_c) >> 15;
            h[j] = (self.lp[j] * (DECAYT[time_idx][j] as i64)) >> 15;
        }

        hadamard8(&mut h);

        for (j, &hj) in h.iter().enumerate() {
            let inj = if (j & 1) != 0 { -x } else { x };
            self.lines[j].write(sat16(((hj * 11_585) >> 15) + inj));
        }

        let rev_level = rev_level.min(127);
        let watt = (127 - rev_level as usize) * 16;
        let w = if rev_level == 0 {
            0i64
        } else {
            (EXPG[watt & 255] >> (watt >> 8)) as i64
        };

        let new_rl = ((o[0] + o[2] + o[4] + o[6]) * w) >> 16;
        let new_rr = ((o[1] + o[3] + o[5] + o[7]) * w) >> 16;

        self.rl_prev2 = self.rl_prev1;
        self.rl_prev1 = new_rl;
        self.rr_prev2 = self.rr_prev1;
        self.rr_prev1 = new_rr;
    }
}
