use std::f64::consts::TAU;

pub const SR: f64 = 48_000.0;

/// Pitch-synchronous analysis of an OPNA single-note waveform.
#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct HarmonicAnalysis {
    pub f0_hz: f64,
    pub period_samples: f64,
    pub hop_sec: f64,
    pub num_harmonics: usize,
    /// Per-frame RMS amplitude (linear).
    pub rms: Vec<f64>,
    /// Per-frame harmonic magnitudes `[frame][k]` where `k = 0..num_harmonics` corresponds to harmonic `k+1`.
    pub harm_mag: Vec<Vec<f64>>,
    /// Per-frame harmonic phases `[frame][k]`.
    pub harm_phase: Vec<Vec<f64>>,
    /// Per-frame non-periodic residual ratio (0.0 = purely periodic, 1.0 = completely non-periodic).
    pub residual_ratio: Vec<f64>,
    /// Peak linear amplitude of the input waveform.
    pub peak_amp: f64,
}

/// Analyze a 48 kHz mono waveform using exact-period DFT every `hop_sec` seconds.
pub fn analyze_pitch_sync(
    samples: &[f32],
    f0_hz: f64,
    hop_sec: f64,
    max_harmonics: usize,
) -> HarmonicAnalysis {
    let period = SR / f0_hz;
    let nyquist_k = ((SR * 0.45) / f0_hz).floor() as usize;
    let num_harmonics = max_harmonics.min(nyquist_k).max(1);
    let hop_samples = (hop_sec * SR).round() as usize;
    let peak_amp = samples
        .iter()
        .fold(0.0f64, |acc, &s| acc.max((s as f64).abs()))
        .max(1e-9);

    let mut rms = Vec::new();
    let mut harm_mag = Vec::new();
    let mut harm_phase = Vec::new();
    let mut residual_ratio = Vec::new();

    // Use 2 periods window when period is short for cleaner harmonic separation
    let win_periods = if period < 160.0 { 2.0 } else { 1.0 };
    let win_len = (period * win_periods).round().max(16.0) as usize;

    let mut pos = 0usize;
    while pos + win_len <= samples.len() {
        let slice = &samples[pos..pos + win_len];

        let mut mean = 0.0f64;
        for &s in slice {
            mean += s as f64;
        }
        mean /= win_len as f64;

        let mut e_total = 0.0f64;
        for &s in slice {
            let v = s as f64 - mean;
            e_total += v * v;
        }
        let frame_rms = (e_total / win_len as f64).sqrt();
        rms.push(frame_rms);

        let mut mags = vec![0.0f64; num_harmonics];
        let mut phases = vec![0.0f64; num_harmonics];
        let mut e_harm = 0.0f64;

        for k in 1..=num_harmonics {
            let omega = TAU * (k as f64) / period;
            let mut re = 0.0f64;
            let mut im = 0.0f64;
            for (n, &s) in slice.iter().enumerate() {
                let v = s as f64 - mean;
                let ang = omega * (n as f64);
                re += v * ang.cos();
                im -= v * ang.sin();
            }
            let scale = 2.0 / (win_len as f64);
            re *= scale;
            im *= scale;
            let mag = (re * re + im * im).sqrt();
            let ph = im.atan2(re);
            mags[k - 1] = mag;
            phases[k - 1] = ph;
            e_harm += 0.5 * mag * mag;
        }

        let res = if frame_rms > 1e-6 {
            let total_var = e_total / (win_len as f64);
            ((total_var - e_harm).max(0.0) / total_var).sqrt().min(1.0)
        } else {
            0.0
        };
        residual_ratio.push(res);
        harm_mag.push(mags);
        harm_phase.push(phases);

        pos += hop_samples;
    }

    HarmonicAnalysis {
        f0_hz,
        period_samples: period,
        hop_sec,
        num_harmonics,
        rms,
        harm_mag,
        harm_phase,
        residual_ratio,
        peak_amp,
    }
}

/// In-place radix-2 Cooley-Tukey FFT (`n` must be a power of 2).
fn fft_in_place(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2usize;
    while len <= n {
        let ang = -TAU / (len as f64);
        let wlen_re = ang.cos();
        let wlen_im = ang.sin();
        let half = len >> 1;
        let mut i = 0usize;
        while i < n {
            let mut w_re = 1.0;
            let mut w_im = 0.0;
            for k in 0..half {
                let u_re = re[i + k];
                let u_im = im[i + k];
                let v_re = re[i + k + half] * w_re - im[i + k + half] * w_im;
                let v_im = re[i + k + half] * w_im + im[i + k + half] * w_re;
                re[i + k] = u_re + v_re;
                im[i + k] = u_im + v_im;
                re[i + k + half] = u_re - v_re;
                im[i + k + half] = u_im - v_im;
                let nw_re = w_re * wlen_re - w_im * wlen_im;
                let nw_im = w_re * wlen_im + w_im * wlen_re;
                w_re = nw_re;
                w_im = nw_im;
            }
            i += len;
        }
        len <<= 1;
    }
}

/// Estimate the effective upper bandwidth (99.2% cumulative spectral energy) of a 48 kHz mono signal.
/// Evaluates BOTH the attack transient (first 80 ms) and the full note, taking the maximum so
/// bright percussive/metallic attacks (like `p_bell`) are never dulled by a long warm sustain!
pub fn estimate_bandwidth_hz(samples: &[f32]) -> f64 {
    let bw_slice = |slice: &[f32]| -> f64 {
        let n_fft = 1024usize;
        let hop = 512usize;
        if slice.len() < n_fft {
            return 12_000.0;
        }
        let win: Vec<f64> = (0..n_fft)
            .map(|i| 0.5 * (1.0 - (TAU * i as f64 / n_fft as f64).cos()))
            .collect();
        let mut bin_power = vec![0.0f64; n_fft / 2];
        let mut re = vec![0.0f64; n_fft];
        let mut im = vec![0.0f64; n_fft];

        let mut pos = 0usize;
        while pos + n_fft <= slice.len() {
            for n in 0..n_fft {
                re[n] = (slice[pos + n] as f64) * win[n];
                im[n] = 0.0;
            }
            fft_in_place(&mut re, &mut im);
            for k in 1..(n_fft / 2) {
                bin_power[k] += re[k] * re[k] + im[k] * im[k];
            }
            pos += hop;
        }

        let total: f64 = bin_power.iter().sum();
        if total <= 1e-12 {
            return 12_000.0;
        }
        let target = total * 0.998;
        let mut acc = 0.0f64;
        for k in 1..(n_fft / 2) {
            acc += bin_power[k];
            if acc >= target {
                return (k as f64) * SR / (n_fft as f64);
            }
        }
        SR * 0.45
    };

    let atk_end = ((0.080 * SR) as usize).min(samples.len());
    bw_slice(&samples[..atk_end]).max(bw_slice(samples))
}

/// Precomputed STFT log-band representation of a reference 48 kHz mono audio signal
/// for fast closed-loop optimization against `tsc-synth`.
pub struct SpectralRef {
    n_fft: usize,
    win: Vec<f64>,
    band_ranges: Vec<(usize, usize)>,
    ref_peak: f64,
    /// Per-active-frame `(sample_pos, weight, band_db[n_bands], frame_rms_db)`.
    frames: Vec<(usize, f64, Vec<f64>, f64)>,
}

impl SpectralRef {
    pub fn new(reference: &[f32]) -> Self {
        let n_fft = 512usize;
        let hop = 256usize;
        let win: Vec<f64> = (0..n_fft)
            .map(|i| 0.5 * (1.0 - (TAU * i as f64 / n_fft as f64).cos()))
            .collect();

        // 20 log-spaced frequency bands from ~90 Hz to ~18 kHz
        let n_bands = 20usize;
        let mut band_ranges = Vec::with_capacity(n_bands);
        for b in 0..n_bands {
            let f0 = 90.0 * (18000.0 / 90.0f64).powf(b as f64 / n_bands as f64);
            let f1 = 90.0 * (18000.0 / 90.0f64).powf((b + 1) as f64 / n_bands as f64);
            let b0 = ((f0 * n_fft as f64 / SR).floor() as usize).clamp(1, n_fft / 2 - 1);
            let b1 = ((f1 * n_fft as f64 / SR).ceil() as usize).clamp(b0 + 1, n_fft / 2);
            band_ranges.push((b0, b1));
        }

        let ref_peak = reference
            .iter()
            .fold(0.0f64, |a, &s| a.max((s as f64).abs()))
            .max(1e-6);

        let mut frames = Vec::new();
        let mut re = vec![0.0f64; n_fft];
        let mut im = vec![0.0f64; n_fft];

        let mut pos = 0usize;
        while pos + n_fft <= reference.len() {
            let mut e = 0.0f64;
            for n in 0..n_fft {
                let v = reference[pos + n] as f64 / ref_peak;
                e += v * v;
                re[n] = v * win[n];
                im[n] = 0.0;
            }
            let rms = (e / n_fft as f64).sqrt();
            if rms < 5.0e-4 {
                pos += hop;
                continue;
            }
            fft_in_place(&mut re, &mut im);
            let mut bands = Vec::with_capacity(n_bands);
            for &(b0, b1) in &band_ranges {
                let mut sum_p = 0.0;
                for k in b0..b1 {
                    sum_p += re[k] * re[k] + im[k] * im[k];
                }
                let avg_mag = (sum_p / ((b1 - b0) as f64)).sqrt() / (n_fft as f64 * 0.25);
                let db = (20.0 * avg_mag.max(1e-6).log10()).max(-55.0);
                bands.push(db);
            }
            let rms_db = (20.0 * rms.max(1e-6).log10()).max(-55.0);
            let weight = rms.sqrt();
            frames.push((pos, weight, bands, rms_db));
            pos += hop;
        }

        Self {
            n_fft,
            win,
            band_ranges,
            ref_peak,
            frames,
        }
    }

    /// Evaluate combined Log-Spectral Distance (in dB) of a candidate 48 kHz mono signal.
    pub fn distance_db(&self, candidate: &[f32]) -> f64 {
        self.distance_db_range(candidate, 0, candidate.len())
    }

    /// Evaluate combined Log-Spectral Distance (in dB) restricted to `[start_sample, end_sample)`.
    pub fn distance_db_range(
        &self,
        candidate: &[f32],
        start_sample: usize,
        end_sample: usize,
    ) -> f64 {
        let mut re = vec![0.0f64; self.n_fft];
        let mut im = vec![0.0f64; self.n_fft];
        let n_bands = self.band_ranges.len();
        let mut total_sq = 0.0f64;
        let mut total_w = 0.0f64;

        for &(pos, weight, ref ref_bands, ref_rms_db) in &self.frames {
            if pos < start_sample || pos + self.n_fft > end_sample || pos + self.n_fft > candidate.len() {
                continue;
            }
            let mut e = 0.0f64;
            for n in 0..self.n_fft {
                let v = candidate[pos + n] as f64 / self.ref_peak;
                e += v * v;
                re[n] = v * self.win[n];
                im[n] = 0.0;
            }
            let rms = (e / self.n_fft as f64).sqrt();
            let cand_rms_db = (20.0 * rms.max(1e-6).log10()).max(-55.0);
            fft_in_place(&mut re, &mut im);

            let mut frame_sq = 0.0f64;
            for (b, &(b0, b1)) in self.band_ranges.iter().enumerate() {
                let mut sum_p = 0.0;
                for k in b0..b1 {
                    sum_p += re[k] * re[k] + im[k] * im[k];
                }
                let avg_mag = (sum_p / ((b1 - b0) as f64)).sqrt() / (self.n_fft as f64 * 0.25);
                let db = (20.0 * avg_mag.max(1e-6).log10()).max(-55.0);
                let diff = ref_bands[b] - db;
                frame_sq += diff * diff;
            }
            let rms_diff = ref_rms_db - cand_rms_db;
            total_sq += weight * (frame_sq / n_bands as f64 + 0.5 * rms_diff * rms_diff);
            total_w += weight;
        }
        if total_w <= 0.0 {
            return 0.0;
        }
        (total_sq / total_w).sqrt()
    }
}
